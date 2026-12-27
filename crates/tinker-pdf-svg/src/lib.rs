//! SVG 1.1: markup in, a display list out, and no PDF vocabulary anywhere.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! The thirteenth leaf, and it is a leaf on ruling 8's *definition* rather than
//! on its shape — bytes and a plain limits struct in, plain structs out. What
//! comes out is a [`Scene`]: filled and stroked paths in user units, with the
//! transforms already composed. Nothing below knows what a page, a content
//! stream or an object is, and the caller that turns a `Scene` into operators
//! is `crates/tinker-pdf/src/epub/`.
//!
//! # Why a display list and not a device
//!
//! The obvious design is a `Device` trait this crate calls back into, which is
//! how `tinker-pdf-content` drives the interpreter (ruling 7). It is the wrong
//! shape here for one reason: ruling 7's seam exists so that *interpretation*
//! happens once and consumers differ, and there is exactly one consumer of an
//! SVG in this repository. A trait would put the facade's vocabulary into this
//! crate's signatures — which is the thing ruling 8 forbids — in exchange for a
//! generality nothing wants. A `Vec` of plain structs costs one allocation per
//! document and keeps the boundary a value.
//!
//! `tinker-pdf-layout` is the precedent: a caller hands it a tree of plain
//! structs and gets boxes back, and ruling 8's amendment names it as the leaf
//! that qualifies on the definition rather than on taking bytes.
//!
//! # What is refused, and why the list is short on purpose
//!
//! An SVG renderer is unbounded if you let it be. Filters, SMIL
//! animation, scripting and `<foreignObject>` are each a whole subsystem, and
//! every one of them is refused **by name and counted** rather than skipped —
//! so a caller learns that a picture was incomplete rather than being handed a
//! plausible one. See [`Warning`].
//!
//! What is *not* refused is the part a book actually uses: geometry, paint,
//! gradients and text.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod clip;
pub mod document;
pub mod gradient;
pub mod marker;
pub mod path;
pub mod scene;
pub mod shape;
pub mod style;
pub mod transform;

#[cfg(test)]
mod tests;

/// Reads a document: bytes and a viewport in, a [`Scene`] out.
///
/// `viewport` is the box the document is being placed in, in user units. It is
/// what a percentage on the root resolves against and what a root that states
/// no size of its own falls back to; `None` is [`scene::DEFAULT_VIEWPORT`].
///
/// # Errors
/// [`Refusal`], whose variants are the whole of what produces no picture at
/// all. Everything else is a [`Scene`] with [`Scene::warnings`] on it.
pub fn read(bytes: &[u8], viewport: Option<(f64, f64)>, limits: &Limits) -> Result<Scene, Refusal> {
    read_with(bytes, viewport, limits, &Context::NONE)
}

/// Reads one element of a document by its `id`: the element, with what it
/// references — `<defs>`, paint servers, clips, masks and other `<use>`s,
/// wherever they are written — drawn in the root's viewport as a `<use>` of
/// it placed in the root would draw it, and nothing else
/// ([`scene::build_element`]).
///
/// So one picture is read out of a document that holds many, as a colour
/// font's `SVG ` table has one document describe several glyphs.
///
/// # Errors
/// [`read`]'s, and [`Refusal::IdUnresolved`] where no element has the id.
pub fn read_element(
    bytes: &[u8],
    id: &str,
    viewport: Option<(f64, f64)>,
    limits: &Limits,
) -> Result<Scene, Refusal> {
    read_element_with(bytes, id, viewport, limits, &Context::NONE)
}

/// [`read_element`], with the document's references reaching what `context`
/// names.
///
/// # Errors
/// [`read_element`]'s.
pub fn read_element_with(
    bytes: &[u8],
    id: &str,
    viewport: Option<(f64, f64)>,
    limits: &Limits,
    context: &Context<'_>,
) -> Result<Scene, Refusal> {
    let tree = document::read(bytes, limits)?;
    scene::build_element_with(&tree, id, viewport, limits, context)
}

/// [`read`], with the document's references reaching what `context` names —
/// an `@import` in a `<style>` element fetched through the caller's
/// container, and a run of text measured by the caller's fonts.
///
/// # Errors
/// [`read`]'s.
pub fn read_with(
    bytes: &[u8],
    viewport: Option<(f64, f64)>,
    limits: &Limits,
    context: &Context<'_>,
) -> Result<Scene, Refusal> {
    let tree = document::read(bytes, limits)?;
    scene::build_with(&tree, viewport, limits, context)
}

/// What a document reaches beyond its own bytes, which this crate does not
/// have and its caller does (ruling 8): the container an `@import` is fetched
/// from, and the fonts a run of text is measured by.
///
/// `#[non_exhaustive]`, made by [`Context::new`] or [`Context::NONE`] and
/// [`Context::with_measure`], so a reach added later is not a break.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Context<'a> {
    /// What `@import` is resolved through — `tinker-pdf-css`'s trait, the
    /// one the EPUB cascade's imports go through, so one adapter answers
    /// both.
    pub imports: &'a dyn tinker_pdf_css::ImportResolver,
    /// What a run of text measures, where the caller can say: the box a
    /// `mask`, a `clip-path` or a paint server in `objectBoundingBox` units
    /// takes a fraction of. `None` leaves text with no box, and such an
    /// effect on it is drawn without the effect and named
    /// [`Warning::TextBoxUnmeasured`].
    pub measure: Option<&'a dyn MeasureText>,
    /// Elements the caller's profile of SVG forbids, by local name: each is
    /// drawn as nothing, its content with it, and named
    /// [`Warning::ElementRestricted`] — so a format that admits less than SVG
    /// 1.1 is read as that format, with no word about the format here.
    pub restricted: &'a [&'a str],
    /// The values of the custom properties `--color0`, `--color1` and on, in
    /// order, each `[r, g, b, alpha]` in `[0, 1]`, which `var()` names in a
    /// `fill`, a `stroke`, a `stop-color` or a `color`: the colour stands for
    /// the value and the alpha is multiplied into the element's own
    /// `fill-opacity`, `stroke-opacity` or `stop-opacity` where it is used,
    /// carried with the paint as it is inherited. A `var()` naming no value
    /// here takes its fallback, and one with none is an unreadable value.
    pub palette: &'a [[f64; 4]],
    /// Whether `currentColor` where no `color` is set is left to the caller,
    /// as [`Paint::Current`], rather than read as `color`'s initial black:
    /// the colour a host sets before the document begins. A `stop-color` of
    /// it is then a colour no stop can hold, and an unreadable value.
    pub foreground: bool,
}

impl<'a> Context<'a> {
    /// Nothing beside the document: every `@import` unresolved, and no run
    /// measured.
    pub const NONE: Context<'static> = Context {
        imports: &tinker_pdf_css::NoImports,
        measure: None,
        restricted: &[],
        palette: &[],
        foreground: false,
    };

    /// `@import` resolved through `imports`.
    #[must_use]
    pub fn new(imports: &'a dyn tinker_pdf_css::ImportResolver) -> Self {
        Context {
            imports,
            measure: None,
            restricted: &[],
            palette: &[],
            foreground: false,
        }
    }

    /// The same reach, with every run of text measured by `measure`.
    #[must_use]
    pub fn with_measure(self, measure: &'a dyn MeasureText) -> Self {
        Context {
            measure: Some(measure),
            ..self
        }
    }

    /// The same reach, the elements `restricted` names drawn as nothing and
    /// named ([`Context::restricted`]).
    #[must_use]
    pub fn with_restricted(self, restricted: &'a [&'a str]) -> Self {
        Context { restricted, ..self }
    }

    /// The same reach, `var(--colorN)` reading entry `N` of `palette`
    /// ([`Context::palette`]).
    #[must_use]
    pub fn with_palette(self, palette: &'a [[f64; 4]]) -> Self {
        Context { palette, ..self }
    }

    /// The same reach, `currentColor` left to the caller where no `color` is
    /// set ([`Context::foreground`]).
    #[must_use]
    pub fn with_foreground(self) -> Self {
        Context {
            foreground: true,
            ..self
        }
    }
}

/// One run's measurement, in the run's own user units: what its glyph cells
/// are made of.
///
/// §7.11 makes the box of text the union of its glyphs' **cells**, and SVG 2
/// §8.10 says what a cell is for horizontal text: the glyph's advance along
/// the baseline, by the font's full ascent above it and descent below it —
/// three numbers a font has and this crate does not (ruling 8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunMetrics {
    /// The run's advance along its baseline: where the next run begins.
    pub advance: f64,
    /// How far the font reaches above the baseline, as a positive length.
    pub ascent: f64,
    /// How far it reaches below, as a positive length.
    pub descent: f64,
}

/// A caller's measurement of a run of text, with the fonts it sets it in.
///
/// The box a run is given is the box of the ink the caller draws only if this
/// is the **same** measurement the caller places the run with: the walk
/// places each run as a caller must — a run with no position of its own
/// beginning where the one before it ended, and a chunk's `text-anchor`
/// applied to the whole chunk's width ([`Node::Text`]) — from these advances.
/// The facade's is the `BookMetrics` its pages are set with.
pub trait MeasureText {
    /// `text`, in `font`. A number that is not finite is no measurement, and
    /// the text is left with no box, as it is without a measurer.
    fn measure(&self, text: &str, font: &TextStyle) -> RunMetrics;
}

/// How much work one document may cost.
///
/// Every field is a ceiling on something an SVG can nest or repeat without
/// bound. They are hardening limits rather than conformance limits: a document
/// past one of them is [`Refusal`], not a smaller picture.
///
/// ```
/// use tinker_pdf_svg::{read, Limits, Refusal};
///
/// let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg">
///     <g><rect width="9" height="9"/></g>
/// </svg>"#;
/// assert!(read(drawing, None, &Limits::DEFAULT).is_ok());
/// // The rectangle is an element within two others.
/// let mut limits = Limits::DEFAULT;
/// limits.max_depth = 2;
/// assert_eq!(read(drawing, None, &limits).err(), Some(Refusal::TooDeep));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Element nesting, which `<g>` and `<svg>` both add to.
    pub max_depth: usize,
    /// Elements read, **and** nodes in the finished scene.
    ///
    /// One number for two things that a `<use>` makes different — an expansion
    /// draws an element that is already in the tree, so a scene may hold more
    /// nodes than the document has elements. They share a cap because a caller
    /// tuning one and not the other would be tuning half a bound, and because
    /// what the number stands for is the same either way: how much of one
    /// picture a consumer has agreed to hold.
    pub max_nodes: usize,
    /// Path commands across the whole document, so that one `d` attribute
    /// cannot be the document.
    pub max_segments: usize,
    /// `<use>` expansions, which are the one place an SVG can grow
    /// multiplicatively.
    pub max_uses: usize,
    /// Distinct [`Warning`]s one scene may carry.
    ///
    /// Warnings are deduplicated, so this fires only on a document with that
    /// many **different** things to say — which one with half a million
    /// distinct unknown element names has, and which no drawing does. Without
    /// it, [`Warning::ElementUnknown`] would let a file choose how much memory
    /// its own diagnostics cost.
    pub max_warnings: usize,
}

impl Limits {
    /// The shipped ceilings.
    pub const DEFAULT: Self = Self {
        max_depth: 64,
        max_nodes: 65_536,
        max_segments: 1 << 20,
        max_uses: 4_096,
        max_warnings: 256,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a document produced no scene at all.
///
/// Distinct from [`Warning`], which is a picture that reached the caller with
/// something missing. A `Refusal` means there is no picture.
///
/// ```
/// use tinker_pdf_svg::{read, Limits, Refusal};
///
/// let why = |bytes: &[u8]| read(bytes, None, &Limits::DEFAULT).err();
/// assert_eq!(why(b"<svg"), Some(Refusal::Unreadable));
/// assert_eq!(why(b"<page/>"), Some(Refusal::NotAnSvg));
/// assert_eq!(why(br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Refusal {
    /// The bytes are not well-formed XML, or the parser refused them — which
    /// includes `<!DOCTYPE` with an internal subset, refused by name.
    ///
    /// Remedy: write the drawing as XML that is well formed, without a document
    /// type of its own.
    Unreadable,
    /// The root element is not an `<svg>`.
    ///
    /// Remedy: give a drawing whose first element is `<svg>`, in the namespace
    /// of SVG.
    NotAnSvg,
    /// Past [`Limits::max_depth`].
    ///
    /// Remedy: write the drawing with fewer groups inside each other.
    /// `svg.max_depth`, of `OpenOptions::limits`, goes no higher than it is by
    /// itself.
    TooDeep,
    /// Past [`Limits::max_nodes`].
    ///
    /// Remedy: simplify the drawing, or split it, or, for one that a document
    /// has or is, raise `svg.max_nodes`, of `OpenOptions::limits`.
    TooManyNodes,
    /// Past [`Limits::max_segments`].
    ///
    /// Remedy: simplify the drawing's paths, or split it, or, for one that a
    /// document has or is, raise `svg.max_segments`, of `OpenOptions::limits`.
    TooManySegments,
    /// Past [`Limits::max_uses`], or a `<use>` — or a `<marker>` — that
    /// reaches itself.
    ///
    /// Remedy: write what is used over again fewer times, and nothing that uses
    /// itself. For a drawing that a document has or is, raise `svg.max_uses`,
    /// of `OpenOptions::limits`.
    TooManyUses,
    /// Selector matching crossed `tinker-pdf-css`'s own budget.
    ///
    /// Named apart from the four above because it is a different half of the
    /// reader and a caller can act on the difference: a document with a million
    /// path segments is [`Refusal::TooManySegments`] and one with a million
    /// selector matches is this. `tinker_pdf::epub::SpineDefect` draws the same
    /// line between `NotStyled` and `NotFragmented`, for the same reason.
    ///
    /// Remedy: write fewer style rules, or simpler ones.
    TooMuchStyle,
    /// [`read_element`] was asked for an `id` no element of the document has:
    /// there is no picture to read, as distinct from an element that drew
    /// nothing.
    ///
    /// Remedy: name an element that the drawing has.
    IdUnresolved,
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Refusal::Unreadable => "the drawing is not well-formed XML",
            Refusal::NotAnSvg => "the first element is no `<svg>`",
            Refusal::TooDeep => "the drawing is nested deeper than is read",
            Refusal::TooManyNodes => "the drawing has more elements than are read",
            Refusal::TooManySegments => "the drawing's paths have more segments than are read",
            Refusal::TooManyUses => "the drawing uses something over again too often or in itself",
            Refusal::TooMuchStyle => "the drawing's style rules take more matching than is done",
            Refusal::IdUnresolved => "the drawing has no element of that id",
        })
    }
}

impl std::error::Error for Refusal {}

/// Something the picture asked for that this build did not draw.
///
/// Ruling 10: every one names what it affected, and a caller that renders an
/// SVG with warnings has a picture that is incomplete in a way it can report.
///
/// Remedy: none is needed where the picture looks as it should. Otherwise draw
/// it with what `docs/features/epub.md` lists as read.
///
/// ```
/// use tinker_pdf_svg::{read, Limits, Warning};
///
/// let drawing = br##"<svg xmlns="http://www.w3.org/2000/svg">
///     <filter id="blur"/>
///     <rect width="9" height="9" filter="url(#blur)"/>
/// </svg>"##;
/// let scene = read(drawing, None, &Limits::DEFAULT)?;
/// assert_eq!(scene.warnings, [Warning::FilterUnsupported]);
/// // The rectangle is drawn without it.
/// assert_eq!(scene.nodes.len(), 1);
/// # Ok::<(), tinker_pdf_svg::Refusal>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Warning {
    /// An element [`Context::restricted`] names, drawn as nothing, its
    /// content with it.
    ElementRestricted(String),
    /// `<filter>` and every `filter=` that names one. A filter is a raster
    /// pipeline and this crate produces geometry.
    ///
    /// Remedy: put a picture of the filtered thing in its place.
    FilterUnsupported,
    /// A `mask` naming no `<mask>`.
    ///
    /// §14.4's `<mask>` is **drawn** since it left the refusal list — its
    /// content as a luminance mask over its region — so this is the reference
    /// that went nowhere, and the element is drawn unmasked: ruling 2's
    /// answer, and `clip-path`'s.
    ///
    /// Remedy: give the mask an `id` that is the one asked for.
    MaskUnresolved,
    /// A `clip-path` naming no `<clipPath>`.
    ///
    /// **Not the element**: a `<clipPath>` of shapes is drawn as a clip since
    /// milestone 4, and one holding `<use>` or `<text>` since those left the
    /// refusal list. This is the reference that went nowhere. The element is
    /// drawn **unclipped**, which is ruling 2's answer and the one that keeps
    /// a picture rather than losing it; the alternative reading of §14.3.1
    /// would clip everything away.
    ///
    /// Remedy: give the clipping path an `id` that is the one asked for.
    ClipPathUnsupported,
    /// A `<clipPath>` child §14.3.5's content model does not admit — a `<g>`,
    /// an `<image>`, or a `<use>` naming anything but a shape or `<text>`
    /// (*"indirect references are an error"*) — which adds nothing to the
    /// clip. The rest of the clip applies.
    ClipChildIgnored,
    /// A `mask`, a `clip-path`, a `fill` or a `stroke` whose
    /// `objectBoundingBox` units needed the box of **text** — a `<text>`, or a
    /// group that holds one — and no measurement of it was had.
    ///
    /// §7.11's box of a run is its glyph cells, and a glyph's extent is a font
    /// metric this crate does not have (ruling 8): a caller that has one hands
    /// it in through [`Context::with_measure`], and the box is then measured.
    /// It is not measured through [`read`], which has no measurer; from a
    /// measurer whose numbers are not finite, or a cell past a double's
    /// range; or for a `mask` or `clip-path` on a `<tspan>`,
    /// which SVG 2 §11.2 resolves against the box of the **whole** `<text>`,
    /// a box not known until its last run is placed. There the text has no
    /// box, and a fraction of nothing would take the ink away: the element is
    /// drawn **unmasked** or **unclipped**, and a paint server's own fallback
    /// stands — `none` where the value stated none — which is ruling 2's
    /// answer. Where shapes or pictures sit beside unmeasured text, theirs is
    /// the box used, smaller than §7.11's by whatever the text reaches past
    /// it.
    ///
    /// Remedy: state the box in the units of the drawing (`userSpaceOnUse`), or
    /// hand in fonts.
    TextBoxUnmeasured,
    /// Something whose coordinates, once every transform above it was
    /// composed, are past a double's range — `scale(1e300)` inside
    /// `scale(1e300)`, or a `markerWidth` of `1e308` under a view box.
    ///
    /// Every number in the document was finite where it was read; their
    /// product is not, and an infinity in a coordinate is a rasterizer with
    /// nothing to draw. The node is **not drawn**, and named: the alternative,
    /// clamping, would put the shape somewhere the file did not.
    ///
    /// Remedy: write the coordinates and the scales in numbers of an ordinary
    /// size.
    GeometryOverflow,
    /// A `marker-start`, `marker-mid` or `marker-end` naming no `<marker>`.
    ///
    /// §11.6.2 makes a reference to nothing an error; the path is drawn
    /// without the decoration, which is ruling 2's answer. A `<marker>` itself
    /// is **drawn** since it left the refusal list — at every vertex §11.6.2
    /// names, turned by `orient`, scaled by `markerUnits` and clipped to its
    /// own viewport — so this is the reference that went nowhere and not the
    /// element.
    ///
    /// Remedy: give the marker an `id` that is the one asked for.
    MarkerUnresolved,
    /// `<foreignObject>`, whose content is a different document language.
    ///
    /// Remedy: write the text as `<text>`, or put a picture in its place.
    ForeignObjectUnsupported,
    /// SMIL — `<animate>`, `<set>`, `<animateTransform>` and relatives. A
    /// static rendering is the first frame, and saying so is the point.
    ///
    /// Remedy: none is needed: a page stands still. Draw the moment that is
    /// wanted.
    AnimationIgnored,
    /// `<script>`, which is never run.
    ///
    /// Remedy: none is needed: no script is run. Draw what it would have drawn.
    ScriptIgnored,
    /// An element from a vocabulary this build does not read.
    ElementUnknown(String),
    /// An attribute value that is not the grammar its property states. The
    /// attribute is dropped and the inherited value stands.
    ValueUnreadable {
        /// The attribute's name.
        attribute: String,
    },
    /// A `<use>` whose `href` names nothing in the document.
    ///
    /// Remedy: give the element an `id` that is the one asked for.
    UseUnresolved,
    /// A `fill` or `stroke` of `url(#name)` naming nothing this build can
    /// paint with. The paint's own fallback stands, or `none` when it stated
    /// none — which is §13.2's answer and not an invention here.
    ///
    /// Remedy: give the gradient or the pattern an `id` that is the one asked
    /// for.
    PaintServerUnresolved,
    /// An at-rule in a `<style>` element this build does not read — anything
    /// but `@media`, `@import`, `@font-face` and `@charset` — or one of those
    /// that was invalid or past a bound: an `@import` after a rule, into a
    /// cascade layer, nested past `MAX_CSS_IMPORT_DEPTH`, importing its own
    /// ancestor, or past the token budget or `MAX_CSS_BYTES` that every
    /// import shares; a `@font-face` with no family or no source. Skipped by
    /// the CSS specification's own recovery, and named.
    AtRuleIgnored,
    /// An `@import` whose sheet the caller's container did not hand back —
    /// or any `@import` at all, through [`read`], which has no container. The
    /// rules after it apply; its own do not.
    ///
    /// Remedy: write the style sheet into the drawing, or hand in what serves
    /// it.
    ImportUnresolved,
    /// `<textPath>`, `<tref>` and `<altGlyph>` — §10.13's text on a path and
    /// its two relatives. Each is a second layout engine.
    ///
    /// Remedy: draw the text as outlines, or on a straight line.
    TextLayoutUnsupported,
}

/// A colour, as three components in `[0, 1]`.
///
/// Not an enum over named colours and hex spellings: those are the *grammar*,
/// and by the time a paint reaches a `Scene` the grammar has been read. A
/// consumer that had to know `rebeccapurple` would be reading CSS twice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// Red, green, blue, each in `[0, 1]`.
    pub rgb: [f64; 3],
}

/// §13.2.3's `spreadMethod`: what a gradient does past the ends of its axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Spread {
    /// `pad`, the initial value: the end stops' colours, out to infinity.
    #[default]
    Pad,
    /// `reflect`: the ramp again, backwards, then forwards, and so on.
    Reflect,
    /// `repeat`: the ramp again from its start, every period.
    Repeat,
}

/// One stop of a gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Position along the gradient, in `[0, 1]`.
    pub offset: f64,
    /// The colour there.
    pub colour: Colour,
    /// `stop-opacity`, in `[0, 1]`.
    pub opacity: f64,
}

/// What a shape is painted with.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Paint {
    /// `none`: the shape contributes no ink on this side.
    None,
    /// A flat colour.
    Solid(Colour),
    /// `currentColor` where no `color` is set, left to the caller
    /// ([`Context::foreground`]): the colour its host sets.
    Current,
    /// `<linearGradient>`.
    ///
    /// The geometry is in **gradient space** and `matrix` maps that space into
    /// the scene's. It is not baked into the two points, and the reason is a
    /// skew: a linear gradient's iso-lines are perpendicular to its axis *in
    /// its own space*, and an affine transform that is not a similarity does
    /// not keep them perpendicular. Two transformed endpoints cannot say that,
    /// and neither can PDF's axial shading — which is why 8.7.4.5.5 puts a
    /// `/Matrix` on the pattern rather than on the shading's coordinates.
    /// §13.2.3's `gradientUnits` and `gradientTransform` both land here.
    Linear {
        /// Start point, in gradient space.
        from: [f64; 2],
        /// End point, in gradient space.
        to: [f64; 2],
        /// Gradient space to the scene's.
        matrix: [f64; 6],
        /// Stops, in ascending offset order.
        stops: Vec<Stop>,
        /// What happens past the axis's ends.
        spread: Spread,
    },
    /// `<radialGradient>`, on the same terms.
    ///
    /// One circle and a focal point, which is §13.2.3's shape and maps onto
    /// 8.7.4.5.4's two circles with the first one's radius at zero. An
    /// `objectBoundingBox` gradient on a shape that is not square is an
    /// **ellipse**, and it is `matrix` that makes it one.
    Radial {
        /// Centre, in gradient space.
        centre: [f64; 2],
        /// Radius, in gradient space.
        radius: f64,
        /// Focal point, which SVG allows to differ from the centre.
        focus: [f64; 2],
        /// Gradient space to the scene's.
        matrix: [f64; 6],
        /// Stops, in ascending offset order.
        stops: Vec<Stop>,
        /// What happens past the circle.
        spread: Spread,
    },
    /// §13.3's `<pattern>`: a tile of nodes, repeated.
    Pattern(Box<Tile>),
}

/// §13.3's pattern tile, which is 8.7.3's tiling pattern by another name.
///
/// The content is in **pattern space** — the referencing element's user
/// space with `patternTransform` applied — so a consumer draws `nodes` once,
/// clips them to `cell`, and repeats the result at every multiple of the
/// cell's width and height, all through `matrix`. A tile carries no matrix
/// of its own inside it for the reason a scene carries none: every transform
/// below pattern space is composed into the nodes already.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// The tile's content, in pattern space.
    pub nodes: Vec<Node>,
    /// The tile, as `x y width height` in pattern space, which is also the
    /// spacing: §13.3's tiles abut.
    pub cell: [f64; 4],
    /// Pattern space to the scene's.
    pub matrix: [f64; 6],
}

/// §10.9's `text-anchor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextAnchor {
    /// `start`, the initial value.
    #[default]
    Start,
    /// `middle`.
    Middle,
    /// `end`.
    End,
}

/// The font a run is set in, as **properties rather than a face**.
///
/// Every field is what the document said, and none of them is a font: this
/// crate has no font vocabulary at all, which is ruling 8 and the reason
/// [`Node::Text`] exists in this shape. See that variant's own note.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// `font-family`, in the author's order, with the generic families left
    /// in — a caller resolving `serif` is answering a question about the faces
    /// it has, which this crate does not have.
    pub families: Vec<String>,
    /// `font-size`, in user units, already resolved through `em` and `%`.
    pub size: f64,
    /// `font-weight`, as a number in `[100, 900]`.
    pub weight: u16,
    /// Whether `font-style` is `italic` or `oblique`. The two are one question
    /// for a caller that has at most one slanted face per family, which is
    /// every caller this repository has.
    pub italic: bool,
    /// `text-anchor`, which decides where the **chunk** sits once its width is
    /// known — and its width is known only to whoever has the metrics.
    pub anchor: TextAnchor,
}

/// §14.3's clipping path, as geometry.
///
/// The **union** of the shapes a `<clipPath>` holds, as one outline of several
/// subpaths, already in the scene's space. A union rather than a list because
/// §14.3.5 has the silhouettes of the children be *"logically OR'd together"* —
/// a consumer handed a list would have to intersect them, which is
/// the opposite operation and would clip away everything two children did not
/// share. One whose union no outline is known to be ([`clip::join`]) is a
/// [`Mask`] of their silhouettes instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The outline.
    pub outline: path::Outline,
    /// `clip-rule`, which is a **separate property** from `fill-rule`: one
    /// shape used as a clip and as a fill can want two different rules.
    pub rule: FillRule,
}

/// §14.4's mask: a second picture whose **luminance** is the first one's
/// alpha, or whose own alpha is.
///
/// Its nodes are drawn like any others — in the scene's space, with every
/// transform composed — and then read for how light they are, or by
/// [`MaskKind::Alpha`] for how opaque: white keeps
/// the masked picture, black removes it, and a grey fades it. Outside
/// `region`, the mask is black. The luminance is CSS Masking 1's, which every
/// reading system computes and which `color-interpolation`'s initial `sRGB`
/// makes the plain weighted sum of the colour's channels; SVG 1.1's own text
/// asked for linearRGB first, and nothing that renders an SVG today does.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    /// The mask's content, in paint order, in the scene's space.
    pub nodes: Vec<Node>,
    /// The mask region — `x`, `y`, `width` and `height` of the `<mask>` — as
    /// an outline in the scene's space. Empty for a region with no area,
    /// which masks everything away.
    ///
    /// `None` for a mask with no region of its own: a `<clipPath>` that holds
    /// text, drawn as the mask of its silhouettes — its shapes and its glyphs
    /// in white — because a glyph's outline is a font's (ruling 8) and a
    /// union of a path and glyphs is not something one clip can say.
    pub region: Option<path::Outline>,
    /// What the content is read for.
    pub kind: MaskKind,
}

/// What a mask's content is read for: CSS Masking 1's `mask-type`, on the
/// `<mask>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MaskKind {
    /// `luminance`, the initial value and all that SVG 1.1 has: how light it is.
    #[default]
    Luminance,
    /// `alpha`: how opaque it is, whatever its colours.
    Alpha,
}

/// SVG 1.1 §11.3's `fill-rule`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FillRule {
    /// `nonzero`, the initial value.
    #[default]
    NonZero,
    /// `evenodd`.
    EvenOdd,
}

/// §11.4's `stroke-linecap`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineCap {
    /// `butt`, the initial value.
    #[default]
    Butt,
    /// `round`.
    Round,
    /// `square`.
    Square,
}

/// §11.4's `stroke-linejoin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineJoin {
    /// `miter`, the initial value.
    #[default]
    Miter,
    /// `round`.
    Round,
    /// `bevel`.
    Bevel,
}

/// How a shape's outline is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// The paint.
    pub paint: Paint,
    /// `stroke-width`, in user units.
    pub width: f64,
    /// `stroke-linecap`.
    pub cap: LineCap,
    /// `stroke-linejoin`.
    pub join: LineJoin,
    /// `stroke-miterlimit`.
    pub miter_limit: f64,
    /// `stroke-dasharray`, empty for a solid line.
    pub dashes: Vec<f64>,
    /// `stroke-dashoffset`.
    pub dash_offset: f64,
    /// `stroke-opacity`, in `[0, 1]`.
    pub opacity: f64,
    /// The matrix from the user space `width`, `dashes` and `dash_offset`
    /// are measured in — the stroked element's own — into the space its
    /// node's geometry is in.
    ///
    /// §11.4 strokes in the element's user space, so `stroke-width="2"`
    /// inside `scale(3)` is six units of the scene wide, and a root `viewBox`
    /// that maps ten units onto a hundred makes every stroke ten times its
    /// number. A [`Node::Path`]'s outline has this matrix composed in already
    /// and its stroke does not: a consumer strokes under it — a `cm` around
    /// the path, its points taken back through the inverse — and a
    /// non-uniform one strokes anisotropically, as §11.4 does. For a
    /// [`Node::Text`] it is the run's own `matrix`, which a consumer sets the
    /// glyphs under anyway.
    pub matrix: [f64; 6],
}

/// One drawable thing.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Node {
    /// A path, already in the coordinate space the scene states.
    Path {
        /// The outline, with every transform composed in.
        outline: path::Outline,
        /// How the interior is painted, and by which rule.
        fill: Paint,
        /// The fill rule.
        rule: FillRule,
        /// `fill-opacity`, in `[0, 1]`.
        fill_opacity: f64,
        /// How the outline is drawn, if at all.
        ///
        /// **Boxed**, and it is a size decision rather than a taste one: a
        /// [`Stroke`] carries its own [`Paint`], which for a gradient is a
        /// `Vec` of stops and a matrix, and most shapes in a real drawing only
        /// fill. Inline it made this variant three times the size of
        /// [`Node::Image`] and every node in a ten-thousand-node scene paid
        /// for it.
        stroke: Option<Box<Stroke>>,
        /// §14.3's clip, or `None` for a node that is not clipped.
        clip: Option<Clip>,
    },
    /// A run of text, carried **unshaped**.
    ///
    /// # The seam, and why it is here
    ///
    /// Ruling 8 forbids this crate from learning what a font is, and setting
    /// text needs one: a face has to be matched per character
    /// (`css-fonts-4` §5.3), shaped through `GSUB`/`GPOS`, and turned into
    /// glyph indices. All three live in `tinker-pdf-font` and
    /// `tinker-pdf-shape`, which this crate does not take an edge to and must
    /// not — an SVG reader that carried a shaper would be unfuzzable on its
    /// own and unpublishable apart from them.
    ///
    /// So the split is: **everything about the document happens here** —
    /// reading `<text>` and `<tspan>`, resolving `x`/`y`/`dx`/`dy` into an
    /// anchor, composing the matrix, and resolving the font *properties*
    /// through the same §6.4 machinery every other element uses — and
    /// **everything about a font happens in the caller**, which is
    /// `crates/tinker-pdf/src/epub/`, using the same `choose` and the same
    /// shaper that set the rest of the book. That is the property worth
    /// having: SVG text and XHTML text in one book cannot be set in two
    /// different faces by two different matchers.
    ///
    /// [`Node::Image`] is the same seam read once already — the crate carries
    /// what the document said and the caller resolves it against what it has.
    ///
    /// # Chunks
    ///
    /// §10.9 starts a **text chunk** at every absolute position, and
    /// [`Node::Text::anchor`] is `None` for a run that continues the one
    /// before it. Where a continuing run *begins* depends on how wide the
    /// previous one was, which is a metric — so the pen is the caller's to
    /// track, and so is `text-anchor`, which cannot be applied until a whole
    /// chunk's width is known.
    Text {
        /// The characters, with `xml:space`'s default white-space handling
        /// already applied.
        text: String,
        /// Where this run starts, in the space `matrix` maps out of, or `None`
        /// to continue from where the previous run ended. `Some` opens a
        /// §10.9 chunk.
        anchor: Option<[f64; 2]>,
        /// Whether the anchor's `x` is an **offset** from where the previous
        /// run ended rather than a position.
        ///
        /// §10.5's rule (b): a character with a `y` and no `x` anywhere above
        /// it opens a chunk at that `y` and at the `x` the previous glyph left
        /// the pen at — which is a metric, so it is the caller's, and what
        /// this crate supplies is the `dx` to add to it.
        continues_x: bool,
        /// §10.5's supplemental rotation of every glyph in the run, in
        /// degrees, about the run's own origin — clockwise, in the downward
        /// space `matrix` maps out of. A run with a rotation is one
        /// character, because each glyph turns about its own origin.
        rotate: f64,
        /// The matrix from that space into the scene's.
        matrix: [f64; 6],
        /// The font properties, resolved but not matched.
        font: TextStyle,
        /// How the glyphs are filled.
        fill: Paint,
        /// `fill-opacity`, and the run's own `opacity` where that was folded
        /// in (see [`Node::Group`]).
        fill_opacity: f64,
        /// How the glyphs are outlined, if at all.
        stroke: Option<Box<Stroke>>,
        /// §11.5's `visibility: hidden`: the run is **laid out and not
        /// painted**. SVG 2's *Controlling visibility* has a hidden element
        /// still affect text layout and count in a bounding box, so the run
        /// is here — its advance moves the pen for the text after it, a chunk
        /// it opens opens there, and its cells are in its `<text>`'s box —
        /// with `fill` none and no `stroke`, and a consumer draws nothing for
        /// it: not a glyph, not an invisible one a reader would extract, and
        /// not a clip's silhouette.
        hidden: bool,
    },
    /// §14.5's group: nodes composited **together**, and then faded and
    /// clipped as one.
    ///
    /// # Why a node holds nodes, when nothing else here nests
    ///
    /// §14.5 makes `opacity` a property of a *rendering*: the subtree is drawn
    /// into an offscreen image, and that image is composited once at the
    /// stated alpha. Multiplying the alpha into every descendant is the same
    /// picture only where nothing in the subtree overlaps anything else in it
    /// — and a fill and its own stroke always overlap, so a flattened group is
    /// too dark along every edge it has. A `clip-path` on a container is the
    /// same shape of problem: §14.3.5 clips the *group's* rendering, and a
    /// descendant with a clip of its own has no per-node spelling of the two.
    ///
    /// So paint order stays a list, and a group is a list inside it. Every
    /// point under a group is still in the scene's own space — a group carries
    /// no matrix, which is the rule `scene`'s header gives for the whole crate.
    ///
    /// A group is made only where it changes the picture. A subtree at full
    /// opacity with no clip is its nodes, inline; and a group of **one** node
    /// that paints once — a fill with no stroke, a stroke with no fill, a run
    /// of text that is only filled — has its opacity folded into that node's
    /// own alpha, because one paint composited at `a` is exactly one paint at
    /// alpha `a`.
    Group {
        /// What the group holds, in paint order, in the scene's own space.
        nodes: Vec<Node>,
        /// §14.5's `opacity`, applied once to the composite, in `[0, 1]`.
        opacity: f64,
        /// §14.3's clip of the element that made the group, or `None`.
        clip: Option<Clip>,
        /// §14.4's mask of the element that made the group, or `None`.
        mask: Option<Box<Mask>>,
    },
    /// An `<image>`, carried **unresolved**.
    ///
    /// The href is not fetched here for the reason `tinker-pdf-css`'s
    /// `ImportResolver` exists: this crate has no container, no filesystem and
    /// no network, which is what makes it a leaf. The caller resolves it
    /// against whatever it has.
    Image {
        /// The `href`, verbatim.
        href: String,
        /// Where it goes, as `x y width height`, in the element's **own** user
        /// space — the space `matrix` maps out of.
        rect: [f64; 4],
        /// The matrix from that space into the scene's, every ancestor's
        /// transform and every viewport composed in.
        matrix: [f64; 6],
        /// `preserveAspectRatio`, verbatim, or `None` for §7.8's initial
        /// `xMidYMid meet`.
        ///
        /// **Carried unresolved for the reason `href` is.** Fitting an image
        /// into `rect` needs the image's *intrinsic* size, which is inside
        /// bytes this crate never sees. The caller that decoded it passes both
        /// to [`transform::view_box`], which is where the grammar already
        /// lives — so the string travels and the reading of it does not
        /// happen twice.
        preserve: Option<String>,
        /// Whether the picture is shown the way up its own file says it is,
        /// `image-orientation: from-image`, or as its samples are stored,
        /// `none` (CSS Images 3 §5.1): the caller's to do, which has the file.
        from_file: bool,
    },
}

/// A whole document, read.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scene {
    /// The `width` and `height` the root states, in user units, after the
    /// viewport mapping.
    pub size: (f64, f64),
    /// What to draw, in document order — which is paint order, because SVG has
    /// no `z-index` and §3.3 makes later elements paint over earlier ones.
    pub nodes: Vec<Node>,
    /// Everything the picture asked for that this build did not draw.
    pub warnings: Vec<Warning>,
    /// Every `@font-face` its `<style>` elements and their imports declared,
    /// in source order, for the caller to load through its container: a face
    /// is a font program, which this crate has no vocabulary for (ruling 8),
    /// and a run naming its family is matched against it there.
    pub font_faces: Vec<tinker_pdf_css::font_face::FontFace>,
}
