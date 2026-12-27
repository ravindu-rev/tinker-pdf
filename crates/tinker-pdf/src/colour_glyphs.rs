//! Colour glyphs into a document: a face's colour tables turned into the
//! Type 3 procedures `DocumentBuilder` writes (`docs/design/colour-fonts.md`).
//!
//! Feature documentation: `docs/features/fonts.md`.
//!
//! A [`ColourFace`] reads a face's `COLR` and `CPAL` once, under the palette
//! its caller chose, and its `sbix` and `CBLC`/`CBDT` strikes, drawn at the
//! strike its caller chose, and turns each glyph a run draws into a procedure
//! in the face's own units, from the first of the design's tables that
//! describes the glyph (*Which table draws a glyph*):
//!
//! 1. `COLR` version 1's paint graph, each paint as the design's construct:
//!    a layer list drawn bottom first, a solid fill of the clip region in its
//!    palette colour and alpha, a glyph's outline as the clip of its child, a
//!    `PaintColrGlyph` as the named glyph's graph in place, the transform
//!    family as `cm`, and the glyph's clip box clipping the whole. A gradient
//!    is an axial, radial or function-based shading whose calculator is its
//!    colour line — the extend's fold, then the stops interpolated in linear
//!    light with their alphas premultiplied, as the CPAL chapter's
//!    *Interpolation of colors* has it — under a luminosity soft mask of its
//!    alphas where a stop is translucent. A composite is its mode's
//!    construct: nothing, one paint, one over the other, a paint in a group
//!    of its own under an alpha soft mask of the other's (through `1 − x`
//!    for the `OUT` modes), or the backdrop and the source's group under the
//!    `/BM` of the same name in a group of their own; the four sums the
//!    transparency model has no spelling for are drawn source-over and
//!    named with their mode.
//! 2. `COLR` version 0's layers, each layer's outline filled in turn with its
//!    palette colour and alpha.
//! 3. `sbix`, then `CBDT`: the chosen strike's graphic as an image XObject,
//!    registered once however many glyphs draw it, placed by the strike's
//!    metrics scaled into the em by `unitsPerEm / ppem`.
//! 4. Its outline, unfilled by any colour of its own, so it paints in the
//!    text's.
//!
//! A foreground colour sets no colour at all, so it paints in whatever colour
//! the text is shown in. [`crate::shaping::write_run`] writes a run through a
//! face where the run names it, and the procedures become a glyph's form in
//! the face's Type 3 fonts (`DocumentBuilder::add_colour_glyph`).
//!
//! A glyph is drawn as one object: its form is a transparency group, so the
//! alpha of the text it is shown in fades the glyph whole. A paint's own alpha
//! is an `/ExtGState` the face registers once per eight-bit value; under a
//! profile that forbids transparency (ISO 19005-1 6.4) such a glyph is drawn
//! as its next table, or its outline, and named (ruling 10).
//!
//! A version 1 node with several parents that draws nothing outside its own
//! glyph outlines is written once, as a form each parent draws, so a graph
//! that fans one table out to many parents writes its tables and not its
//! paths — while its forms nest within `MAX_NESTED_FORMS`, the depth this
//! engine draws nested content to below a page's run; every walk
//! is held to [`MAX_DRAWN_PAINTS`] paints, past which the glyph is drawn as
//! its next table and named (ruling 1), and so is a graph whose groups alone
//! nest past `MAX_NESTED_FORMS`.
//!
//! Every number reaches the content through one rounding to a ten-thousandth
//! of a font unit, and every angle reaches a matrix through
//! `tinker_pdf_math::affine`'s, so the procedures
//! are the same bytes on every target (ruling 4).

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::build::{
    BlendMode, CalculatorOp, ColourGlyph, CompressedImage, DeviceSpace, DocumentBuilder, ExtGState,
    FormXObject, Function, ImageData, MaskKind, Shading, StateMask, TransparencyGroup,
};
use tinker_pdf_cos::{jpeg_shape, png_image, tiff_image, ArchivalPart};
use tinker_pdf_filters::Limits;
use tinker_pdf_font::colr::{ClipBox, ColourLine, ColrDeltas, Extend, Paint, PaintGraph, PaintId};
use tinker_pdf_font::variation::gvar::Gvar;
use tinker_pdf_font::variation::metrics::Hvar;
use tinker_pdf_font::variation::{DesignSpace, Instance as FontInstance, Location};
use tinker_pdf_font::{
    glyf, CbdtImage, Cff, Cff2, ColourBitmaps, ColourIndex, Colr, Cpal, Graphic, Layer,
    LayerColour, Outline, Sbix, Segment, Sfnt, SvgTable,
};
use tinker_pdf_math::affine;
use tinker_pdf_shape::Shaper;

use crate::ramps::{bisect, fold};
use crate::shaping::{write_run, Run};

/// How a face is drawn ([`ColourProgram`]), and what the tables of one say that a
/// [`ColourWarning`] is of.
pub use tinker_pdf_filters::GzipError;
pub use tinker_pdf_font::colr::{ColrRefusal, ColrWarning, CompositeMode};
pub use tinker_pdf_font::{CbdtRefusal, PaletteChoice, SbixRefusal, StrikeChoice, SvgRefusal};
/// Which way a line in a colour face runs ([`ColourText::direction`]).
///
/// A line that runs to the left has the space after its last word at its left end, whichever way
/// its letters are read:
///
/// ```
/// use tinker_pdf::colour_glyphs::{write_texts, BaseDirection, ColourProgram, ColourText};
/// # use tinker_pdf::colour_glyphs::{PaletteChoice, StrikeChoice};
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let face = ColourProgram {
/// #     resource: b"Signs",
/// #     name: b"TwoColours",
/// #     program: &program,
/// #     instance: None,
/// #     palette: PaletteChoice::Default,
/// #     strike: StrikeChoice::Largest,
/// # };
/// # let matrix = [1.0, 0.0, 0.0, 1.0, 20.0, 20.0];
/// let begins_at = |direction: BaseDirection| -> Option<f64> {
///     let line = ColourText { text: "A ", direction, size: 60.0, matrix };
///     let mut builder = DocumentBuilder::new();
///     let written = write_texts(&mut builder, &face, &[line])?;
///     builder.add_page(200.0, 100.0, |page| page.raw(&written.contents[0]));
///     let page = Document::open(builder.finish()).ok()?.page(0)?;
///     Some(page.analysis(&RenderOptions::default()).marks?.points.0)
/// };
/// // The space is 18 points wide.
/// assert_eq!(begins_at(BaseDirection::LeftToRight), Some(23.0));
/// assert_eq!(begins_at(BaseDirection::RightToLeft), Some(41.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub use tinker_pdf_shape::bidi::BaseDirection;

/// `glyf`, whose outlines a TrueType face carries.
const GLYF: u32 = u32::from_be_bytes(*b"glyf");
/// `CFF `, whose outlines an `OTTO` face carries.
const CFF: u32 = u32::from_be_bytes(*b"CFF ");
/// `CFF2`, whose outlines a variable `OTTO` face carries.
const CFF2: u32 = u32::from_be_bytes(*b"CFF2");
/// `COLR`.
const COLR: u32 = u32::from_be_bytes(*b"COLR");
/// `CPAL`.
const CPAL: u32 = u32::from_be_bytes(*b"CPAL");
/// `sbix`.
const SBIX: u32 = u32::from_be_bytes(*b"sbix");
/// `CBLC`.
const CBLC: u32 = u32::from_be_bytes(*b"CBLC");
/// `CBDT`.
const CBDT: u32 = u32::from_be_bytes(*b"CBDT");
/// `SVG `.
const SVG: u32 = u32::from_be_bytes(*b"SVG ");

/// The elements the SVG chapter's *SVG capability requirements and
/// restrictions* forbids in a glyph's document, which a conforming
/// application "must ignore and not render": `<text>`, `<font>` and the
/// elements of each, `<foreignObject>`, `<switch>`, `<script>`, `<a>` and
/// `<view>`.
#[cfg(feature = "svg")]
const OPENTYPE_RESTRICTED: &[&str] = &[
    "text",
    "tspan",
    "tref",
    "textPath",
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "glyphRef",
    "font",
    "font-face",
    "font-face-src",
    "font-face-uri",
    "font-face-format",
    "font-face-name",
    "glyph",
    "missing-glyph",
    "hkern",
    "vkern",
    "foreignObject",
    "switch",
    "script",
    "a",
    "view",
];

/// The most bytes one bitmap glyph's graphic may decode to: 64 MiB, a strike
/// of four thousand pixels to the em in RGBA, past any a face carries. One
/// past it is refused by its decoder and the glyph drawn as its next table
/// (ruling 1); a graphic passed through builds no raster and meets no cap.
///
/// The largest pictures that a face of pictures can have, in pixels to its size:
///
/// ```
/// use tinker_pdf::colour_glyphs::MAX_BITMAP_BYTES;
///
/// let largest = ((MAX_BITMAP_BYTES / 4) as f64).sqrt(); // Four bytes to a pixel.
/// assert_eq!(largest, 4096.0);
/// ```
pub const MAX_BITMAP_BYTES: usize = 1 << 26;

/// The most paints one glyph's version 1 graph is walked through, counting a
/// node each time a path reaches it outside a shared form.
///
/// The font crate holds a graph to `MAX_PAINT_NODES` tables and its paths to
/// `MAX_PAINT_DEPTH`, which bounds the tables and not the paths: a layer list
/// naming the same table twice at each of sixty-four levels is sixty-four
/// tables and 2^64 paths. A shared table that draws only inside its own
/// outlines is one form however many paths reach it; one that does not is
/// drawn where it stands, and this caps those walks.
///
/// Whether a face that a program makes will be drawn as it is made:
///
/// ```
/// use tinker_pdf::colour_glyphs::MAX_DRAWN_PAINTS;
///
/// let is_drawn = |layers: usize, paints: usize| layers * paints <= MAX_DRAWN_PAINTS;
/// assert!(is_drawn(200, 5) && !is_drawn(200, 500));
/// ```
pub const MAX_DRAWN_PAINTS: usize = 1 << 16;

/// The most levels of forms one glyph's version 1 graph nests below the
/// glyph's own form: a shared table's form, a composite's groups and a
/// translucent gradient's soft mask a level each.
///
/// This engine runs content [`tinker_pdf_content::MAX_FORM_DEPTH`] streams
/// below a page and draws nothing deeper, so a fan-out that wrote every
/// shared table as a form nested its leaves past it and drew them as
/// nothing, silently. The glyph's procedure and its own form are two of
/// those levels, so a run written into a page's content, as
/// `shaping::write_run` writes one, draws a glyph within this whole. A
/// shared table whose form would nest past it is drawn where it stands, as
/// one with a single parent is, its paints counted against
/// [`MAX_DRAWN_PAINTS`]; a graph whose groups alone nest past it is drawn as
/// its next table and named, [`ColourWarning::GraphTooLarge`].
pub(crate) const MAX_NESTED_FORMS: usize = tinker_pdf_content::MAX_FORM_DEPTH as usize - 2;

/// What a colour glyph could not be drawn as its tables describe it, and what
/// it was drawn as instead (ruling 10). Each names the glyph.
///
/// Remedy: none is needed where the glyph looks as it should. Otherwise use
/// another version of the font.
///
/// What to tell whoever chose a face whose signs come out in one colour:
///
/// ```
/// use tinker_pdf::colour_glyphs::ColourWarning;
///
/// let told = |warning: &ColourWarning| match warning {
///     ColourWarning::TransparencyForbidden { .. } => "Keep the document as another kind of file.",
///     ColourWarning::SvgWarning { .. } => "Nearly all of the sign is there.",
///     _ => "Try another version of the font.",
/// };
/// let warning = ColourWarning::TransparencyForbidden { glyph: 7 };
/// assert_eq!(told(&warning), "Keep the document as another kind of file.");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColourWarning {
    /// The glyph's description needs transparency — an alpha below one, a
    /// gradient's soft mask, or a composite's group, soft mask or blend mode
    /// — and the document's profile forbids it (ISO 19005-1 6.4): drawn as
    /// its next table, or its outline in the text's colour.
    ///
    /// Remedy: write under part 2 or later, or without a profile, to have the
    /// glyph as its font describes it.
    TransparencyForbidden {
        /// The glyph.
        glyph: u16,
    },
    /// A `COLR` version 1 gradient the chapter calls ill-formed, which paints
    /// nothing, the rest of the graph drawn: a linear gradient whose `p0p1` or
    /// `p0p2` has no length or whose two are parallel (*Linear gradients*), a
    /// radial gradient of two equal circles or of two of no radius (*Radial
    /// gradients*), a colour line that repeats or reflects over stops at one
    /// offset (*Color lines*), and a sweep that does so over no angle
    /// (*Sweep gradients*).
    GradientIllFormed {
        /// The glyph.
        glyph: u16,
        /// The paint format: 4 to 9.
        format: u8,
    },
    /// A `COLR` version 1 gradient whose colour line names the text's own
    /// colour, 0xFFFF: a procedure every run of the glyph shares cannot state
    /// the colour a run is shown in, and the CPAL chapter's interpolation of
    /// it in linear light has no construct that leaves it unstated. The glyph
    /// is drawn as its next table, or its outline.
    ForegroundStop {
        /// The glyph.
        glyph: u16,
    },
    /// A `COLR` version 1 composite drawn source-over — the backdrop, then the
    /// source over it — in place of the mode it names: `COMPOSITE_SRC_ATOP`,
    /// `COMPOSITE_DEST_ATOP`, `COMPOSITE_XOR` or `COMPOSITE_PLUS`, each a sum
    /// of two terms ISO 32000-2's transparency model has no construct for.
    CompositeDrawnSourceOver {
        /// The glyph.
        glyph: u16,
        /// The mode the table names.
        mode: CompositeMode,
    },
    /// A `COLR` version 1 graph with no clip box whose paints are not all
    /// bounded by a glyph's outline (*Metrics and boundedness of color glyphs
    /// using version 1 formats*): not drawn, so the glyph is drawn as its
    /// next table, or its outline.
    Unbounded {
        /// The glyph.
        glyph: u16,
    },
    /// A `COLR` version 1 graph whose walk passed [`MAX_DRAWN_PAINTS`], whose
    /// groups nest past the levels of forms below its own that this engine
    /// draws when a page's run shows it, a shared table's form that
    /// could not be written, or a gradient whose colour line is past what one
    /// calculator function holds (7.10.5, and the builder's limits on it): the
    /// glyph is drawn as its next table, or its outline.
    GraphTooLarge {
        /// The glyph.
        glyph: u16,
    },
    /// A solid paint naming an entry the palette does not have: the glyph is
    /// drawn as its next table, or its outline, as a version 0 glyph missing
    /// a layer is.
    PaletteEntryMissing {
        /// The glyph.
        glyph: u16,
        /// The entry.
        entry: u16,
    },
    /// A transform whose matrix is no number — a skew at a right angle — or
    /// flattens the plane: what it holds is not drawn, the rest of the graph
    /// is.
    TransformUnusable {
        /// The glyph.
        glyph: u16,
    },
    /// What reading the glyph's graph tolerated or refused, as the font
    /// crate names it: a refused table is not drawn, the rest of the graph
    /// is (*Color glyphs as a directed acyclic graph*).
    Read {
        /// The glyph.
        glyph: u16,
        /// The reader's warning.
        warning: ColrWarning,
    },
    /// A bitmap glyph whose bitmap was not drawn, and why: the glyph is
    /// drawn as its next table, or its outline.
    BitmapRefused {
        /// The glyph.
        glyph: u16,
        /// Why.
        refusal: BitmapRefusal,
    },
    /// An `SVG ` glyph whose document was not read — the table refused it,
    /// or the scene did: the glyph is drawn as its next table, or its
    /// outline.
    SvgRefused {
        /// The glyph.
        glyph: u16,
        /// Which refused it, and why.
        refusal: SvgGlyphRefusal,
    },
    /// What reading an `SVG ` glyph's element passed over, as the scene names
    /// it: an element the SVG chapter forbids, a filter, a value that is not
    /// its property's grammar. The rest of the element is drawn.
    #[cfg(feature = "svg")]
    SvgWarning {
        /// The glyph.
        glyph: u16,
        /// The scene's warning.
        warning: tinker_pdf_svg::Warning,
    },
    /// Nodes of an `SVG ` glyph's scene the writer could not write — a
    /// shading the builder refused, an `<image>` no `data:` URL resolved —
    /// drawn as nothing, the rest of the element drawn.
    SvgNodesUnwritten {
        /// The glyph.
        glyph: u16,
        /// How many.
        nodes: usize,
    },
}

/// Why an `SVG ` glyph's document was not read.
///
/// Whether the drawings of a face are at fault as a whole, or the one of a sign:
///
/// ```
/// use tinker_pdf::colour_glyphs::{ColourWarning, SvgGlyphRefusal, SvgRefusal};
///
/// let is_the_table = |warning: &ColourWarning| {
///     matches!(warning, ColourWarning::SvgRefused { refusal: SvgGlyphRefusal::Document(_), .. })
/// };
/// let refusal = SvgGlyphRefusal::Document(SvgRefusal::Malformed);
/// assert!(is_the_table(&ColourWarning::SvgRefused { glyph: 7, refusal }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SvgGlyphRefusal {
    /// The document index refused it: an offset or length of zero, one past
    /// the table, or a gzip-encoded document that does not inflate within
    /// its cap.
    Document(SvgRefusal),
    /// `tinker_pdf_svg` refused the document or the element: markup it does
    /// not read, past a limit, or no element of the glyph's id.
    #[cfg(feature = "svg")]
    Scene(tinker_pdf_svg::Refusal),
    /// This build was made without what reads one, its feature `svg`
    /// ([`BuildFeature::Svg`](crate::BuildFeature::Svg)).
    ///
    /// Remedy: build the engine with the feature `svg`, which it has by default.
    NotInThisBuild,
}

/// Why a bitmap glyph's bitmap was not drawn.
///
/// What to tell whoever chose a face with a sign that is not in its colours:
///
/// ```
/// use tinker_pdf::colour_glyphs::{BitmapRefusal, ColourWarning};
///
/// let told = |warning: &ColourWarning| match warning {
///     ColourWarning::BitmapRefused { glyph, refusal: BitmapRefusal::Undecodable } => {
///         format!("The picture of glyph {glyph} is damaged.")
///     }
///     _ => "It is drawn in one colour.".to_string(),
/// };
/// let warning = ColourWarning::BitmapRefused { glyph: 7, refusal: BitmapRefusal::Undecodable };
/// assert_eq!(told(&warning), "The picture of glyph 7 is damaged.");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BitmapRefusal {
    /// The `sbix` reader refused the glyph's data in a strike, and no strike
    /// holds a bitmap it reads.
    Sbix(SbixRefusal),
    /// The `CBLC`/`CBDT` reader refused it likewise.
    Cbdt(CbdtRefusal),
    /// The graphic is no PNG, JPEG or TIFF its decoder reads, decodes past
    /// [`MAX_BITMAP_BYTES`], or is one the builder refused.
    ///
    /// Remedy: use another version of the font.
    Undecodable,
    /// A bitmap with nothing to place it by: a strike of no pixels an em, a
    /// `CBDT` glyph of no width or height, or one whose metrics carry no
    /// horizontal bearings — small metrics its strike's flags give vertical
    /// text alone — which a horizontal run cannot place.
    ///
    /// Remedy: use another version of the font.
    Unplaced,
}

/// A colour face as a caller has it, by its program, and how a document draws
/// its glyphs ([`write_texts`]).
///
/// A line of signs in the colours that their face has for them:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::colour_glyphs::{write_texts, ColourProgram, ColourText, WrittenTexts};
/// use tinker_pdf::colour_glyphs::{BaseDirection, PaletteChoice, StrikeChoice};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// let face = ColourProgram {
///     resource: b"Signs",
///     name: b"TwoColours",
///     program: &program,
///     instance: None,
///     palette: PaletteChoice::Default,
///     strike: StrikeChoice::Largest,
/// };
/// let matrix = [1.0, 0.0, 0.0, 1.0, 20.0, 20.0];
/// let line = ColourText { text: "AA", direction: BaseDirection::Auto, size: 60.0, matrix };
/// let written: WrittenTexts = write_texts(&mut builder, &face, &[line]).ok_or("no font")?;
/// assert!(written.warnings.is_empty());
/// builder.add_page(200.0, 100.0, |page| page.raw(&written.contents[0]));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # assert!(page.render(&RenderOptions::default()).data.chunks(3).any(|rgb| rgb[0] != rgb[1]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ColourProgram<'a> {
    /// What the document calls the face: a resource name nothing has yet.
    pub resource: &'a [u8],
    /// The name its descriptors have.
    pub name: &'a [u8],
    /// Its program, an sfnt.
    pub program: &'a [u8],
    /// Where in its design space a variable face is drawn, and `None` for where it
    /// is by itself.
    pub instance: Option<&'a FontInstance>,
    /// The palette its glyphs are drawn in.
    pub palette: PaletteChoice,
    /// The strike its bitmap glyphs are drawn at, of those that have them:
    /// [`StrikeChoice::Largest`] loses least on a page that is zoomed or printed.
    pub strike: StrikeChoice,
}

/// One line of text to be drawn in a colour face.
///
/// A sign that is written up the side of a page:
///
/// ```
/// use tinker_pdf::colour_glyphs::{BaseDirection, ColourText};
///
/// let size = 24.0;
/// let up_the_side = [0.0, 1.0, -1.0, 0.0, 36.0, 72.0]; // A quarter turn, at 36, 72.
/// let sign = ColourText { text: "A", direction: BaseDirection::Auto, size, matrix: up_the_side };
/// // Along the line on the page: up.
/// assert_eq!((sign.matrix[0] * sign.size, sign.matrix[1] * sign.size), (0.0, 24.0));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ColourText<'a> {
    /// The text, which is shaped.
    pub text: &'a str,
    /// The direction UAX #9 resolves the line from.
    pub direction: BaseDirection,
    /// Its size, in points.
    pub size: f64,
    /// Its text matrix (9.4.2), which puts it on the page.
    pub matrix: [f64; 6],
}

/// What [`write_texts`] wrote.
///
/// Whether every sign that was asked for is in its colours:
///
/// ```
/// use tinker_pdf::colour_glyphs::{ColourWarning, WrittenTexts};
///
/// let is_as_asked = |written: &WrittenTexts| {
///     written.warnings.is_empty() && written.contents.iter().all(|content| !content.is_empty())
/// };
/// let mut written = WrittenTexts { contents: vec![b"(\x01) Tj".to_vec()], warnings: Vec::new() };
/// assert!(is_as_asked(&written));
/// written.warnings.push(ColourWarning::PaletteEntryMissing { glyph: 1, entry: 9 });
/// assert!(!is_as_asked(&written));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WrittenTexts {
    /// The content that draws each line, in their order, for a page's
    /// `PageBuilder::raw`: empty for one that shaped to no glyphs.
    pub contents: Vec<Vec<u8>>,
    /// What drawing the face's glyphs met, each once, in the order met.
    pub warnings: Vec<ColourWarning>,
}

/// Registers a colour face with `builder` and writes `texts` in it, each a line
/// of its own: every glyph they show is drawn as the face's colour tables have
/// it, in the document's own Type 3 fonts.
///
/// One call for a caller that has the face's bytes and the text, however many
/// pages the lines go on: a face is a document's once.
///
/// ```
/// use tinker_pdf::colour_glyphs::{write_texts, ColourProgram, PaletteChoice, StrikeChoice};
/// use tinker_pdf::DocumentBuilder;
///
/// let mut builder = DocumentBuilder::new();
/// let face = ColourProgram {
///     resource: b"C0",
///     name: b"Colours",
///     program: b"no font",
///     instance: None,
///     palette: PaletteChoice::Default,
///     strike: StrikeChoice::Largest,
/// };
/// assert!(write_texts(&mut builder, &face, &[]).is_none());
/// ```
///
/// `None`, with nothing written, for a program that is no sfnt, a resource name
/// the document has a font under, and an instance the face does not have or whose
/// tables are refused.
pub fn write_texts(
    builder: &mut DocumentBuilder,
    face: &ColourProgram<'_>,
    texts: &[ColourText<'_>],
) -> Option<WrittenTexts> {
    let sfnt = Sfnt::parse(face.program)?;
    let mut colour = ColourFace::new(&sfnt, face.palette).with_strike(face.strike);
    let mut coordinates = Vec::new();
    if let Some(instance) = face.instance {
        let location = DesignSpace::read(&sfnt).ok()?.location(instance).ok()?;
        coordinates = location.coordinates().to_vec();
        colour = colour.at(instance)?;
    }
    if !colour.register(builder, face.resource, face.name) {
        return None;
    }
    let shaper = Shaper::new(&sfnt).with_coordinates(&coordinates);
    let contents = texts.iter().map(|line| {
        let mut out = Vec::new();
        let run = Run {
            font: face.resource,
            shaper,
            size: line.size,
            matrix: line.matrix,
            text: line.text,
            direction: line.direction,
            colour: Some(&colour),
        };
        write_run(builder, &mut out, &run);
        out
    });
    Some(WrittenTexts {
        contents: contents.collect(),
        warnings: colour.warnings(),
    })
}

/// A face's colour glyphs, read under one palette, for one document.
///
/// Plumbing, hidden since it reads a face that a caller of the facade alone
/// cannot open: [`write_texts`] is it, of a face's bytes.
///
/// One per face and palette, as the design has one set of Type 3 fonts per
/// face and palette: register it under its own resource name with
/// [`ColourFace::register`], and name it on every [`crate::shaping::Run`] in
/// that resource. It remembers the `/ExtGState`s and forms it registered with
/// the builder it serves, so it serves one builder.
#[doc(hidden)]
pub struct ColourFace<'a> {
    sfnt: &'a Sfnt<'a>,
    colr: Option<Colr<'a>>,
    cpal: Option<Cpal<'a>>,
    palette: u16,
    /// The `sbix` strikes.
    sbix: Option<Sbix<'a>>,
    /// The `CBLC`/`CBDT` strikes.
    bitmaps: Option<ColourBitmaps<'a>>,
    /// The `SVG ` document index.
    svg: Option<SvgTable<'a>>,
    /// Which strike a bitmap glyph is drawn at.
    strike: StrikeChoice,
    /// The paint alphas whose `/ExtGState` this face has registered.
    alphas: RefCell<BTreeSet<u8>>,
    /// The composite modes whose blend mode's `/ExtGState` this face has
    /// registered, by `compositeMode`.
    blends: RefCell<BTreeSet<u8>>,
    /// Each distinct bitmap the face's glyphs drew, by its kind, its size
    /// where its bytes do not state it, and its bytes: the image it was
    /// registered as, or why it was not.
    images: RefCell<BTreeMap<BitmapKey<'a>, Registered>>,
    /// What drawing its glyphs met, each once, in the order met.
    warnings: RefCell<Vec<ColourWarning>>,
    /// The instance its colour glyphs are drawn at ([`ColourFace::at`]), or
    /// `None` for the outlines and values as written.
    at: Option<AtInstance<'a>>,
}

/// Where a face's colour glyphs are drawn at an instance of their design
/// space ([`ColourFace::at`]): its normalized coordinates, and the tables
/// that vary there, each read once.
struct AtInstance<'a> {
    location: Location,
    /// `COLR`'s variation data at the location.
    deltas: Option<ColrDeltas<'a>>,
    /// `gvar`, where the face's outlines are in `glyf` and vary.
    gvar: Option<Gvar<'a>>,
    /// `CFF2`, where the face's outlines are in it.
    cff2: Option<Cff2<'a>>,
    /// `HVAR`, where the face has one.
    hvar: Option<Hvar<'a>>,
}

/// What registering a bitmap graphic came to: the image, or why there is
/// none.
type Registered = Result<Embedded, Unembedded>;

/// A bitmap's key in the face's map of its images: its kind, its size where
/// its bytes do not state it, and its bytes.
type BitmapKey<'a> = (u8, [u8; 2], &'a [u8]);

/// What a bitmap image is drawn from.
#[derive(Clone, Copy, Debug)]
enum Bitmap<'a> {
    /// A graphic in a format of its own — PNG, JPEG or TIFF — which states
    /// its own size.
    Graphic(Graphic, &'a [u8]),
    /// A `CBDT` glyph's uncompressed pixels, `width` × `height` of them from
    /// the top, each blue, green, red and alpha, the colour premultiplied
    /// (*Uncompressed color bitmaps*).
    Bgra {
        width: u8,
        height: u8,
        pixels: &'a [u8],
    },
}

impl<'a> Bitmap<'a> {
    /// The face's key for the bitmap's image: its kind, its size where its
    /// bytes do not state it, and its bytes.
    fn key(self) -> BitmapKey<'a> {
        match self {
            Bitmap::Graphic(graphic, data) => (graphic_key(graphic), [0, 0], data),
            Bitmap::Bgra {
                width,
                height,
                pixels,
            } => (BGRA_KEY, [width, height], pixels),
        }
    }
}

/// A bitmap graphic registered as an image XObject: its name and its size in
/// pixels.
#[derive(Clone, Debug)]
struct Embedded {
    name: Vec<u8>,
    width: u32,
    height: u32,
}

/// Why a bitmap graphic was not registered.
#[derive(Clone, Copy, Debug)]
enum Unembedded {
    /// Its decoder or the builder refused it.
    Refused,
    /// It needs a soft mask, and the profile forbids transparency.
    Forbidden,
}

impl core::fmt::Debug for ColourFace<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ColourFace")
            .field("colr", &self.colr.as_ref().map(Colr::version))
            .field("cpal", &self.cpal.is_some())
            .field("palette", &self.palette)
            .field("svg", &self.svg.is_some())
            .field("sbix", &self.sbix.is_some())
            .field("cbdt", &self.bitmaps.is_some())
            .field("strike", &self.strike)
            .finish_non_exhaustive()
    }
}

/// One glyph's procedure: what it draws, in font units, and the box it draws
/// inside.
struct Drawn {
    content: Vec<u8>,
    bbox: Option<[f64; 4]>,
}

impl<'a> ColourFace<'a> {
    /// The colour glyphs of `sfnt`, in the palette `palette` chooses.
    ///
    /// A `COLR` with no `CPAL` beside it is ignored, as the COLR chapter's
    /// *Overview* says, and a face with neither draws every glyph as its
    /// outline.
    #[must_use]
    pub fn new(sfnt: &'a Sfnt<'a>, palette: PaletteChoice) -> ColourFace<'a> {
        let cpal = sfnt.table(CPAL).and_then(Cpal::parse);
        let colr = cpal.as_ref().and(sfnt.table(COLR)).and_then(Colr::parse);
        let palette = cpal.as_ref().map_or(0, |cpal| cpal.choose(palette));
        // *Table dependencies*: a strike's offsets run over `maxp`'s glyphs.
        let sbix = sfnt
            .glyph_count()
            .zip(sfnt.table(SBIX))
            .and_then(|(count, table)| Sbix::parse(table, count));
        let bitmaps = sfnt
            .table(CBLC)
            .zip(sfnt.table(CBDT))
            .and_then(|(cblc, cbdt)| ColourBitmaps::parse(cblc, cbdt));
        let svg = sfnt.table(SVG).and_then(SvgTable::parse);
        ColourFace {
            sfnt,
            colr,
            cpal,
            palette,
            sbix,
            bitmaps,
            svg,
            strike: StrikeChoice::Largest,
            alphas: RefCell::new(BTreeSet::new()),
            blends: RefCell::new(BTreeSet::new()),
            images: RefCell::new(BTreeMap::new()),
            warnings: RefCell::new(Vec::new()),
            at: None,
        }
    }

    /// The same face, its colour glyphs drawn at `instance` of its design
    /// space (`docs/design/colour-fonts.md`, *COLR version 1*): each variable
    /// paint's, colour stop's and clip box's fields with their deltas there,
    /// read from `COLR`'s item variation store through its delta-set index
    /// map at the instance's normalized coordinates, and each outline a
    /// paint, a layer or a plain glyph draws, and each glyph's advance, the
    /// instance's — `gvar`'s or `CFF2`'s outlines, and `HVAR`'s advances or,
    /// in a `glyf` face with no `HVAR`, the phantom points', rounded to whole
    /// font units as a static instance rounds them. The coordinates are the
    /// ones FT-05 normalizes for [`DocumentBuilder::add_embedded_font_at`],
    /// so a face's colour glyphs and its outline glyphs are drawn at one
    /// instance; a face that does not vary is its own instance.
    ///
    /// `None` where the face's design space or a variation table a drawing
    /// reads is refused, or `instance` names an instance the face does not
    /// have, as the builder refuses such a face.
    #[must_use]
    pub fn at(mut self, instance: &FontInstance) -> Option<ColourFace<'a>> {
        let space = DesignSpace::read(self.sfnt).ok()?;
        let location = space.location(instance).ok()?;
        if !space.is_variable() {
            return Some(self);
        }
        let colr_refused = self
            .colr
            .as_ref()
            .is_some_and(|colr| colr.warnings().contains(&ColrWarning::VariationsRefused));
        if colr_refused {
            return None;
        }
        self.at = Some(AtInstance {
            deltas: self.colr.as_ref().map(|colr| colr.deltas_at(&location)),
            gvar: Gvar::read(self.sfnt, &space).ok()?,
            cff2: match self.sfnt.table(CFF2) {
                Some(table) if self.sfnt.table(GLYF).is_none() => Some(Cff2::parse(table).ok()?),
                _ => None,
            },
            hvar: Hvar::read(self.sfnt, &space).ok()?,
            location,
        });
        Some(self)
    }

    /// `COLR`'s variation data at the instance the face is drawn at, `None`
    /// where it is drawn at none.
    fn deltas(&self) -> Option<&ColrDeltas<'a>> {
        self.at.as_ref().and_then(|at| at.deltas.as_ref())
    }

    /// A glyph's outline in font units, at the instance the face is drawn at
    /// where it is drawn at one: `glyf`'s moved by `gvar`, a glyph whose
    /// variation data is refused at its default, as `glyf::outline_at` asks,
    /// and `CFF2`'s blended; a `CFF ` face's as written. At no instance, as
    /// written ([`outline_of`]).
    fn outline(&self, glyph: u16) -> Option<Outline> {
        let Some(at) = &self.at else {
            return outline_of(self.sfnt, glyph);
        };
        if self.sfnt.table(GLYF).is_some() {
            return glyf::outline_at(self.sfnt, glyph, at.gvar.as_ref(), &at.location)
                .ok()
                .or_else(|| glyf::outline(self.sfnt, glyph));
        }
        if let Some(cff2) = &at.cff2 {
            return cff2.outline_at(glyph, &at.location).ok();
        }
        outline_of(self.sfnt, glyph)
    }

    /// A glyph's advance in font units: `hmtx`'s, or at the instance the face
    /// is drawn at, `HVAR`'s there or, in a `glyf` face with no `HVAR`, its
    /// phantom points', rounded to whole font units, `floor(v + ½)`, as a
    /// static instance writes it (`docs/design/variable-fonts.md`, "The
    /// numeric model", 9).
    fn advance(&self, glyph: u16) -> f64 {
        let written = || self.sfnt.advance(glyph).map_or(0.0, f64::from);
        let Some(at) = &self.at else {
            return written();
        };
        let varied = match &at.hvar {
            Some(hvar) => hvar
                .advance_at(self.sfnt, glyph, &at.location)
                .ok()
                .flatten(),
            None if at.gvar.is_some() => {
                glyf::phantom_points_at(self.sfnt, glyph, at.gvar.as_ref(), &at.location)
                    .ok()
                    .map(|p| p[1][0].saturating_sub(p[0][0]))
            }
            None => None,
        };
        // A whole number of font units well inside an `f64`'s exact range.
        varied.map_or_else(written, |advance| advance.round() as f64)
    }

    /// The same face, each bitmap glyph drawn at the strike `strike` picks
    /// among those that hold it (`docs/design/colour-fonts.md`, *The strike a
    /// glyph is drawn at*). A face is drawn at [`StrikeChoice::Largest`]
    /// until it is told otherwise: the most pixels an em, which a page zoomed
    /// or printed loses least of.
    #[must_use]
    pub fn with_strike(mut self, strike: StrikeChoice) -> ColourFace<'a> {
        self.strike = strike;
        self
    }

    /// The strike the face's bitmap glyphs are drawn at.
    #[must_use]
    pub fn strike(&self) -> StrikeChoice {
        self.strike
    }

    /// Whether the face carries colour glyphs this module draws: a `COLR`
    /// with its `CPAL`, an `SVG `, an `sbix`, or a `CBLC` with its `CBDT`.
    #[must_use]
    pub fn has_colour(&self) -> bool {
        self.colr.is_some() || self.svg.is_some() || self.sbix.is_some() || self.bitmaps.is_some()
    }

    /// The palette the glyphs are drawn in.
    #[must_use]
    pub fn palette(&self) -> u16 {
        self.palette
    }

    /// Registers the face with `builder` as a colour face under `resource`,
    /// its descriptors naming `name` (`DocumentBuilder::add_colour_font`).
    pub fn register(&self, builder: &mut DocumentBuilder, resource: &[u8], name: &[u8]) -> bool {
        builder.add_colour_font(resource, name, self.sfnt.units_per_em.max(1))
    }

    /// What drawing the face's glyphs met so far, each once, in the order
    /// met.
    #[must_use]
    pub fn warnings(&self) -> Vec<ColourWarning> {
        self.warnings.borrow().clone()
    }

    fn warn(&self, warning: ColourWarning) {
        let mut warnings = self.warnings.borrow_mut();
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }

    /// Adds the procedure of every glyph of `glyphs` the face registered
    /// under `resource` has none for yet, so a run of them can be written.
    ///
    /// Returns false where the builder refused a procedure — `resource` is no
    /// colour face of it.
    pub fn add_glyphs(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyphs: impl IntoIterator<Item = u16>,
    ) -> bool {
        for glyph in glyphs {
            if builder.has_colour_glyph(resource, glyph) {
                continue;
            }
            let drawn = self.procedure(builder, resource, glyph);
            let advance = self.advance(glyph);
            let added = builder.add_colour_glyph(
                resource,
                &ColourGlyph {
                    id: glyph,
                    advance,
                    bbox: drawn.bbox.unwrap_or([0.0; 4]),
                    content: if drawn.bbox.is_some() {
                        &drawn.content
                    } else {
                        b""
                    },
                },
            );
            if !added {
                return false;
            }
        }
        true
    }

    /// `glyph`'s procedure, from the first table that describes it.
    fn procedure(&self, builder: &mut DocumentBuilder, resource: &[u8], glyph: u16) -> Drawn {
        if let (Some(colr), Some(cpal)) = (&self.colr, &self.cpal) {
            if let Some(graph) = colr.paint_graph(glyph) {
                if let Some(drawn) = self.graph(builder, resource, glyph, &graph, colr) {
                    return drawn;
                }
            }
            if let Some(layers) = colr.layers(glyph, cpal, self.palette) {
                if let Some(drawn) = self.layers(builder, resource, glyph, &layers) {
                    return drawn;
                }
            }
        }
        if let Some(drawn) = self.svg_glyph(builder, resource, glyph) {
            return drawn;
        }
        if let Some(drawn) = self.sbix_bitmap(builder, resource, glyph) {
            return drawn;
        }
        if let Some(drawn) = self.cbdt_bitmap(builder, resource, glyph) {
            return drawn;
        }
        self.plain(glyph)
    }

    /// The glyph's `SVG ` description (*Glyph Identifiers*): the element
    /// `glyph<id>` of its document, read by `tinker_pdf_svg::read_element` as
    /// a `<use>` of it would draw it, in the em square as the initial
    /// viewport, and written through `epub/svg.rs`'s scene writer under the
    /// flip the chapter's *Coordinate systems and glyph metrics* states — the
    /// document's units are font units, its origin the glyph's and its y axis
    /// downward — so `[1 0 0 −1 0 0]`, the root's `viewBox` and size already
    /// mapped onto the em by the read, the viewport unclipped.
    ///
    /// The read takes the chapter's restrictions — the elements it forbids
    /// drawn as nothing and named by the scene — the chosen palette as
    /// `var(--colorN)`'s values, each entry's alpha multiplied into the
    /// opacity of what it colours (*Color palettes*), and `currentColor`
    /// where no `color` is set left as the text's own colour (*Colors*),
    /// which the procedure then sets no colour for. The form's box is the
    /// scene's ink, strokes widened by their reach. An `<image>` resolves
    /// only from a `data:` URL, the one source a font's document has.
    ///
    /// `None` where no record holds the glyph, where the table or the scene
    /// refuses its document, and, under a profile that forbids transparency,
    /// where the scene needs an alpha, a group, a mask or an image's;
    /// each named.
    #[cfg(feature = "svg")]
    fn svg_glyph(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
    ) -> Option<Drawn> {
        let table = self.svg.as_ref()?;
        let document = match table.document(glyph) {
            Ok(Some(document)) => document,
            Ok(None) => return None,
            Err(refusal) => {
                self.warn(ColourWarning::SvgRefused {
                    glyph,
                    refusal: SvgGlyphRefusal::Document(refusal),
                });
                return None;
            }
        };
        let em = f64::from(self.sfnt.units_per_em.max(1));
        let palette = self.svg_palette();
        let context = tinker_pdf_svg::Context::NONE
            .with_restricted(OPENTYPE_RESTRICTED)
            .with_palette(&palette)
            .with_foreground();
        let scene = match tinker_pdf_svg::read_element_with(
            &document.data,
            &document.element,
            Some((em, em)),
            &tinker_pdf_svg::Limits::DEFAULT,
            &context,
        ) {
            Ok(scene) => scene,
            Err(refusal) => {
                self.warn(ColourWarning::SvgRefused {
                    glyph,
                    refusal: SvgGlyphRefusal::Scene(refusal),
                });
                return None;
            }
        };
        for warning in &scene.warnings {
            self.warn(ColourWarning::SvgWarning {
                glyph,
                warning: warning.clone(),
            });
        }
        let Some([x0, y0, x1, y1]) = scene_bounds(&scene.nodes).filter(is_area) else {
            // An element that draws nothing: the glyph is its width.
            return Some(Drawn {
                content: Vec::new(),
                bbox: None,
            });
        };
        if forbids_transparency(builder) && scene_transparent(&scene.nodes) {
            self.warn(ColourWarning::TransparencyForbidden { glyph });
            return None;
        }
        let bbox = [x0, -y1, x1, -y0];
        let mut prefix = resource.to_vec();
        prefix.extend_from_slice(format!(".g{glyph}v").as_bytes());
        let (content, drawn) = crate::epub::svg::scene_operators(
            builder,
            &scene,
            [1.0, 0.0, 0.0, -1.0, 0.0, 0.0],
            bbox,
            &prefix,
            Limits::new(MAX_BITMAP_BYTES),
            data_image,
        );
        let unwritten = drawn.refused + drawn.images_unresolved;
        if unwritten > 0 {
            self.warn(ColourWarning::SvgNodesUnwritten {
                glyph,
                nodes: unwritten,
            });
        }
        Some(Drawn {
            content,
            bbox: Some(bbox),
        })
    }

    /// The glyph's `SVG ` description, in a build without what reads one: named
    /// where there is one, and never drawn.
    #[cfg(not(feature = "svg"))]
    fn svg_glyph(&self, _: &mut DocumentBuilder, _: &[u8], glyph: u16) -> Option<Drawn> {
        let refusal = match self.svg.as_ref()?.document(glyph) {
            Ok(Some(_)) => SvgGlyphRefusal::NotInThisBuild,
            Ok(None) => return None,
            Err(refusal) => SvgGlyphRefusal::Document(refusal),
        };
        self.warn(ColourWarning::SvgRefused { glyph, refusal });
        None
    }

    /// The chosen palette's entries as `var(--colorN)`'s values, each
    /// `[r, g, b, alpha]` in `[0, 1]`, as far as the palette's records reach.
    #[cfg(feature = "svg")]
    fn svg_palette(&self) -> Vec<[f64; 4]> {
        let Some(cpal) = self.cpal.as_ref() else {
            return Vec::new();
        };
        (0..cpal.entry_count())
            .map_while(|entry| cpal.colour(self.palette, entry))
            .map(|rgba| [rgba.red, rgba.green, rgba.blue, rgba.alpha].map(|c| f64::from(c) / 255.0))
            .collect()
    }

    /// The glyph's `sbix` bitmap at the strike [`ColourFace::with_strike`]
    /// picks, as an image placed by *Glyph data*: its left edge
    /// `originOffsetX` and its bottom `originOffsetY` of the strike's pixels
    /// from the graphic's origin, which is the drawing position for a glyph
    /// with no contour and its bounding box's lower left for one with
    /// contours, every pixel `unitsPerEm / ppem` of the em — and the outline
    /// over it in the text's colour where bit 1 of the header's flags asks for
    /// it (*Header*).
    ///
    /// `None` where no strike holds the glyph — a strike whose data the
    /// reader refused named — or where its graphic was not embedded.
    fn sbix_bitmap(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
    ) -> Option<Drawn> {
        let sbix = self.sbix.as_ref()?;
        let Some(strike) = sbix.choose_strike(glyph, self.strike) else {
            let refused = (0..sbix.strikes().len()).find_map(|at| sbix.glyph(at, glyph).err());
            if let Some(refusal) = refused {
                self.warn(ColourWarning::BitmapRefused {
                    glyph,
                    refusal: BitmapRefusal::Sbix(refusal),
                });
            }
            return None;
        };
        let found = sbix.glyph(strike, glyph).ok().flatten()?;
        let ppem = sbix.strikes().get(strike).map_or(0, |size| size.ppem);
        if ppem == 0 {
            self.warn(ColourWarning::BitmapRefused {
                glyph,
                refusal: BitmapRefusal::Unplaced,
            });
            return None;
        }
        let embedded = self.embed(
            builder,
            resource,
            glyph,
            Bitmap::Graphic(found.graphic, found.data),
        )?;
        let scale = f64::from(self.sfnt.units_per_em.max(1)) / f64::from(ppem);
        let outline = self.outline(glyph).filter(|o| !o.is_empty());
        let (x, y) = outline
            .as_ref()
            .and_then(Outline::bounds)
            .map_or((0.0, 0.0), |(x0, y0, _, _)| (x0, y0));
        let left = x + f64::from(found.origin_x) * scale;
        let bottom = y + f64::from(found.origin_y) * scale;
        let rect = [
            left,
            bottom,
            left + f64::from(embedded.width) * scale,
            bottom + f64::from(embedded.height) * scale,
        ];
        let mut content = Vec::new();
        place_image(&mut content, &embedded.name, rect);
        let mut bbox = is_area(&rect).then_some(rect);
        if sbix.draws_outlines() {
            if let Some(outline) = &outline {
                path(&mut content, outline);
                content.extend_from_slice(b"f\n");
                bbox = union(bbox, box_of(outline));
            }
        }
        Some(Drawn { content, bbox })
    }

    /// The glyph's `CBDT` bitmap at the strike [`ColourFace::with_strike`]
    /// picks, as an image placed by its metrics (*Glyph metrics*): its left
    /// edge `horiBearingX` and its top `horiBearingY` of the strike's pixels
    /// from the pen, `width` by `height` of them, every pixel `unitsPerEm /
    /// ppemX` of the em across and `unitsPerEm / ppemY` up. A PNG is its
    /// image, as an uncompressed bitmap's pixels are; a composite's
    /// components are each an image, its top-left corner where the composite
    /// puts it in that box, drawn in record order and clipped to the box.
    ///
    /// `None` where no strike holds the glyph — a strike whose data the
    /// reader refused named — where its metrics carry no horizontal bearings,
    /// or where its graphic, or a component's, was not embedded.
    fn cbdt_bitmap(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
    ) -> Option<Drawn> {
        let bitmaps = self.bitmaps.as_ref()?;
        let Some(strike) = bitmaps.choose_strike(glyph, self.strike) else {
            let refused =
                (0..bitmaps.strikes().len()).find_map(|at| bitmaps.glyph(at, glyph).err());
            if let Some(refusal) = refused {
                self.warn(ColourWarning::BitmapRefused {
                    glyph,
                    refusal: BitmapRefusal::Cbdt(refusal),
                });
            }
            return None;
        };
        let found = bitmaps.glyph(strike, glyph).ok().flatten()?;
        let metrics = found.metrics;
        let unplaced = ColourWarning::BitmapRefused {
            glyph,
            refusal: BitmapRefusal::Unplaced,
        };
        let Some(bearings) = metrics.horizontal else {
            self.warn(unplaced);
            return None;
        };
        if found.ppem_x == 0 || found.ppem_y == 0 || metrics.width == 0 || metrics.height == 0 {
            self.warn(unplaced);
            return None;
        }
        let em = f64::from(self.sfnt.units_per_em.max(1));
        let (across, up) = (em / f64::from(found.ppem_x), em / f64::from(found.ppem_y));
        let left = f64::from(bearings.bearing_x) * across;
        let top = f64::from(bearings.bearing_y) * up;
        // The box `width` by `height` pixels at `(x, y)` pixels right of and
        // down from the glyph's top-left corner.
        let at = |x: i32, y: i32, width: u8, height: u8| -> [f64; 4] {
            let x0 = left + f64::from(x) * across;
            let y1 = top - f64::from(y) * up;
            [
                x0,
                y1 - f64::from(height) * up,
                x0 + f64::from(width) * across,
                y1,
            ]
        };
        let rect = at(0, 0, metrics.width, metrics.height);
        let mut content = Vec::new();
        match &found.image {
            CbdtImage::Composite(parts) => {
                let mut images = Vec::with_capacity(parts.len());
                for part in parts {
                    if part.width == 0 || part.height == 0 {
                        continue;
                    }
                    let bitmap = cbdt_bitmap_of(&part.image, part.width, part.height)?;
                    let embedded = self.embed(builder, resource, glyph, bitmap)?;
                    images.push((embedded, at(part.x, part.y, part.width, part.height)));
                }
                content.extend_from_slice(b"q\n");
                operator(&mut content, &rect_operands(rect), b"re");
                content.extend_from_slice(b"W n\n");
                for (embedded, part) in images {
                    place_image(&mut content, &embedded.name, part);
                }
                content.extend_from_slice(b"Q\n");
            }
            image => {
                let bitmap = cbdt_bitmap_of(image, metrics.width, metrics.height)?;
                let embedded = self.embed(builder, resource, glyph, bitmap)?;
                place_image(&mut content, &embedded.name, rect);
            }
        }
        Some(Drawn {
            content,
            bbox: Some(rect),
        })
    }

    /// `bitmap` as an image XObject of the face, registered once per
    /// distinct bitmap however many glyphs or runs draw it (*Bitmaps in a
    /// PDF*): a PNG through `tinker_pdf_cos::png_image`, which passes its
    /// `IDAT` through where K-03.9's rule admits it and otherwise decodes it,
    /// its alpha an `/SMask`; a JPEG as it is, under `/DCTDecode`; a TIFF
    /// through `tinker_pdf_cos::tiff_image`; and a `CBDT` glyph's
    /// uncompressed pixels as their colour divided by their alpha, the
    /// straight colour an image under an `/SMask` of that alpha is drawn
    /// with (11.6.5.3), the mask left out where every pixel is opaque. Its
    /// samples are the device space the graphic states, which for a `CBDT`
    /// bitmap is sRGB whatever a PNG's chunks say (*Compressed color
    /// bitmaps*, *Uncompressed color bitmaps*), as every RGB colour here is.
    ///
    /// `None`, named for `glyph`, where its decoder refuses it, it decodes
    /// past [`MAX_BITMAP_BYTES`], the builder refuses it, or it needs a soft
    /// mask and the profile forbids transparency.
    fn embed(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
        bitmap: Bitmap<'a>,
    ) -> Option<Embedded> {
        let key = bitmap.key();
        let known = self.images.borrow().get(&key).cloned();
        let outcome = match known {
            Some(outcome) => outcome,
            None => {
                let outcome = self.register_image(builder, resource, bitmap);
                self.images.borrow_mut().insert(key, outcome.clone());
                outcome
            }
        };
        match outcome {
            Ok(embedded) => Some(embedded),
            Err(Unembedded::Refused) => {
                self.warn(ColourWarning::BitmapRefused {
                    glyph,
                    refusal: BitmapRefusal::Undecodable,
                });
                None
            }
            Err(Unembedded::Forbidden) => {
                self.warn(ColourWarning::TransparencyForbidden { glyph });
                None
            }
        }
    }

    /// One bitmap, prepared and registered under the next name of the
    /// face's own.
    fn register_image(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        bitmap: Bitmap<'_>,
    ) -> Registered {
        let limits = Limits::new(MAX_BITMAP_BYTES);
        let mut name = resource.to_vec();
        name.extend_from_slice(format!(".b{}", self.images.borrow().len()).as_bytes());
        let register = |builder: &mut DocumentBuilder, image: &ImageData<'_>, width, height| {
            let masked = matches!(
                image,
                ImageData::Compressed(CompressedImage {
                    soft_mask: Some(_),
                    ..
                })
            );
            if masked && forbids_transparency(builder) {
                return Err(Unembedded::Forbidden);
            }
            if !builder.add_image(&name, image) {
                return Err(Unembedded::Refused);
            }
            Ok(Embedded {
                name: name.clone(),
                width,
                height,
            })
        };
        let (graphic, data) = match bitmap {
            Bitmap::Graphic(graphic, data) => (graphic, data),
            Bitmap::Bgra {
                width,
                height,
                pixels,
            } => {
                let (colour, alpha) = straight_colour(pixels);
                let mask = alpha
                    .as_deref()
                    .map(|alpha| tinker_pdf_cos::build::SoftMask {
                        width: u32::from(width),
                        height: u32::from(height),
                        bits_per_component: 8,
                        filter: None,
                        data: alpha,
                    });
                let image = ImageData::Compressed(CompressedImage {
                    width: u32::from(width),
                    height: u32::from(height),
                    bits_per_component: 8,
                    color_space: tinker_pdf_cos::build::ImageColorSpace::DeviceRgb,
                    filter: None,
                    data: &colour,
                    color_key_mask: None,
                    soft_mask: mask,
                });
                return register(builder, &image, u32::from(width), u32::from(height));
            }
        };
        match graphic {
            Graphic::Png => {
                let prepared = png_image(data, &limits).map_err(|_| Unembedded::Refused)?;
                register(
                    builder,
                    &prepared.image(),
                    prepared.width(),
                    prepared.height(),
                )
            }
            Graphic::Tiff => {
                let prepared = tiff_image(data, &limits).map_err(|_| Unembedded::Refused)?;
                register(
                    builder,
                    &prepared.image(),
                    prepared.width(),
                    prepared.height(),
                )
            }
            Graphic::Jpeg => {
                let (width, height, _) = jpeg_shape(data).ok_or(Unembedded::Refused)?;
                register(builder, &ImageData::Jpeg(data), width, height)
            }
        }
    }

    /// The glyph's outline, filled in whatever colour the text is shown in.
    fn plain(&self, glyph: u16) -> Drawn {
        let mut content = Vec::new();
        let Some(outline) = self.outline(glyph).filter(|o| !o.is_empty()) else {
            return Drawn {
                content,
                bbox: None,
            };
        };
        path(&mut content, &outline);
        content.extend_from_slice(b"f\n");
        Drawn {
            content,
            bbox: box_of(&outline),
        }
    }

    /// COLR version 0's layers, bottom first (*BaseGlyph and Layer records*):
    /// each layer's outline filled under `q`/`Q` in its palette colour, its
    /// alpha through an `/ExtGState`, a foreground layer setting no colour.
    /// Layers composite by simple alpha compositing (*Compositing and
    /// blending*), which is ISO 32000-2 11.3.3's formula under `Normal`.
    ///
    /// `None` where an alpha is needed and the profile forbids it, which the
    /// caller draws as the outline.
    fn layers(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
        layers: &[Layer],
    ) -> Option<Drawn> {
        let mut content = Vec::new();
        let mut bbox: Option<[f64; 4]> = None;
        for layer in layers {
            let Some(outline) = self.outline(layer.glyph).filter(|o| !o.is_empty()) else {
                continue;
            };
            content.extend_from_slice(b"q\n");
            if let LayerColour::Colour(colour) = layer.colour {
                if colour.alpha < 255 {
                    let state = self.alpha_state(builder, resource, glyph, colour.alpha)?;
                    crate::form_data::write_name(&mut content, &state);
                    content.extend_from_slice(b" gs\n");
                }
                rgb(&mut content, [colour.red, colour.green, colour.blue]);
            }
            path(&mut content, &outline);
            content.extend_from_slice(b"f\nQ\n");
            bbox = union(bbox, box_of(&outline));
        }
        Some(Drawn { content, bbox })
    }

    /// COLR version 1's graph (*COLR version 1 rendering algorithm*), each
    /// paint as the design's construct, under the glyph's clip box.
    ///
    /// `None` — the glyph then drawn as its next table — for a graph with no
    /// clip box that is not bounded, one past [`MAX_DRAWN_PAINTS`], one
    /// naming a palette entry the palette lacks or a gradient stop in the
    /// text's colour, and one needing an alpha the profile forbids; each
    /// named.
    fn graph(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
        graph: &PaintGraph,
        colr: &Colr<'_>,
    ) -> Option<Drawn> {
        for warning in graph.warnings() {
            self.warn(ColourWarning::Read {
                glyph,
                warning: *warning,
            });
        }
        let survey = Survey::of(graph, self);
        if survey.nested(graph.root()) > MAX_NESTED_FORMS {
            self.warn(ColourWarning::GraphTooLarge { glyph });
            return None;
        }
        let clip = colr
            .clip_box(glyph)
            .map(|clip| clip_rect(clip, self.deltas()));
        let bounds = match clip {
            Some(rect) => Some(rect),
            None if survey.bounded(graph.root()) => survey.extent(graph.root()),
            None => {
                self.warn(ColourWarning::Unbounded { glyph });
                return None;
            }
        };
        let mut walk = Walk {
            face: self,
            builder,
            resource,
            glyph,
            graph,
            survey: &survey,
            forms: BTreeMap::new(),
            drawn: 0,
            made: 0,
            failed: None,
        };
        let mut content = Vec::new();
        if let Some(rect) = clip {
            content.extend_from_slice(b"q\n");
            operator(&mut content, &rect_operands(rect), b"re");
            content.extend_from_slice(b"W n\n");
        }
        walk.paint(&mut content, graph.root(), bounds);
        if clip.is_some() {
            content.extend_from_slice(b"Q\n");
        }
        if let Some(failure) = walk.failed {
            self.warn(failure);
            return None;
        }
        Some(Drawn {
            content,
            bbox: bounds,
        })
    }

    /// The `/ExtGState` setting the non-stroking alpha to `alpha` over 255,
    /// registered once per value; `None`, warning, where the profile forbids
    /// transparency.
    fn alpha_state(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        glyph: u16,
        alpha: u8,
    ) -> Option<Vec<u8>> {
        if forbids_transparency(builder) {
            self.warn(ColourWarning::TransparencyForbidden { glyph });
            return None;
        }
        let mut name = resource.to_vec();
        name.extend_from_slice(format!(".ca{alpha}").as_bytes());
        if self.alphas.borrow().contains(&alpha) {
            return Some(name);
        }
        let state = ExtGState {
            fill_alpha: Some(f64::from(alpha) / 255.0),
            ..ExtGState::default()
        };
        if !builder.add_ext_gstate(&name, &state) {
            return None;
        }
        self.alphas.borrow_mut().insert(alpha);
        Some(name)
    }

    /// The `/ExtGState` setting the blend mode `blend`, which composite mode
    /// `mode` is written with, registered once per mode; `None` where the
    /// builder refuses it. The caller has asked whether the profile admits
    /// transparency.
    fn blend_state(
        &self,
        builder: &mut DocumentBuilder,
        resource: &[u8],
        mode: CompositeMode,
        blend: BlendMode,
    ) -> Option<Vec<u8>> {
        let key = CompositeMode::ALL
            .iter()
            .position(|m| *m == mode)
            .and_then(|at| u8::try_from(at).ok())?;
        let mut name = resource.to_vec();
        name.extend_from_slice(format!(".bm{key}").as_bytes());
        if self.blends.borrow().contains(&key) {
            return Some(name);
        }
        let state = ExtGState {
            blend_mode: Some(blend),
            ..ExtGState::default()
        };
        if !builder.add_ext_gstate(&name, &state) {
            return None;
        }
        self.blends.borrow_mut().insert(key);
        Some(name)
    }
}

/// What a version 1 graph is, found before it is drawn: how many parents each
/// node has, which nodes paint outside every outline below them, and each
/// node's extent.
struct Survey {
    /// How many edges reach each reachable node.
    parents: BTreeMap<PaintId, usize>,
    /// Whether a node paints outside every glyph outline below it: a solid
    /// or a gradient with no `PaintGlyph` between it and the node.
    exposed: BTreeMap<PaintId, bool>,
    /// Whether a node is bounded (*Metrics and boundedness of color glyphs
    /// using version 1 formats*).
    bounded: BTreeMap<PaintId, bool>,
    /// The box of a node's outlines in its own space: what a bounded node
    /// can draw inside.
    extent: BTreeMap<PaintId, Option<[f64; 4]>>,
    /// How many levels the forms a node's own drawing writes nest, below
    /// where it is drawn.
    height: BTreeMap<PaintId, usize>,
    /// The shared nodes written once as a form their parents draw: each one
    /// whose form nests within [`MAX_NESTED_FORMS`].
    formed: BTreeSet<PaintId>,
}

impl Survey {
    /// Surveys every node a path from the root reaches, each once, children
    /// before parents.
    fn of(graph: &PaintGraph, face: &ColourFace<'_>) -> Survey {
        let mut survey = Survey {
            parents: BTreeMap::new(),
            exposed: BTreeMap::new(),
            bounded: BTreeMap::new(),
            extent: BTreeMap::new(),
            height: BTreeMap::new(),
            formed: BTreeSet::new(),
        };
        // Depth-first from the root, without recursion: a node is finished
        // once its children are. The reader holds the graph acyclic.
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        let mut stack = vec![(graph.root(), false)];
        survey.parents.insert(graph.root(), 0);
        while let Some((id, finished)) = stack.pop() {
            if finished {
                order.push(id);
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            stack.push((id, true));
            let children = graph.paint(id).map(Paint::children).unwrap_or_default();
            for child in children {
                *survey.parents.entry(child).or_insert(0) += 1;
                if !seen.contains(&child) {
                    stack.push((child, false));
                }
            }
        }
        for id in order {
            let Some(paint) = graph.paint(id) else {
                continue;
            };
            let children = paint.children();
            let any = |map: &BTreeMap<PaintId, bool>| {
                children
                    .iter()
                    .any(|c| map.get(c).copied().unwrap_or(false))
            };
            let all = |map: &BTreeMap<PaintId, bool>| {
                children.iter().all(|c| map.get(c).copied().unwrap_or(true))
            };
            let child_extent =
                |survey: &Survey, child: &PaintId| survey.extent.get(child).copied().flatten();
            let (exposed, bounded, extent) = match paint {
                // A fill paints the whole region it is drawn in: bounded only
                // by an outline above it or the clip box.
                Paint::Solid { .. }
                | Paint::LinearGradient { .. }
                | Paint::RadialGradient { .. }
                | Paint::SweepGradient { .. } => (true, false, None),
                Paint::Glyph { glyph, .. } => {
                    let outline = face.outline(*glyph).as_ref().and_then(box_of);
                    (false, true, outline)
                }
                Paint::Layers(_) => (
                    any(&survey.exposed),
                    all(&survey.bounded),
                    children
                        .iter()
                        .fold(None, |held, c| union(held, child_extent(&survey, c))),
                ),
                Paint::ColrGlyph { paint, .. } => (
                    survey.exposed.get(paint).copied().unwrap_or(false),
                    survey.bounded.get(paint).copied().unwrap_or(true),
                    child_extent(&survey, paint),
                ),
                Paint::Composite {
                    source,
                    mode,
                    backdrop,
                } => {
                    let bounded = |c: &PaintId| survey.bounded.get(c).copied().unwrap_or(true);
                    let (s, b) = (bounded(source), bounded(backdrop));
                    // *Format 32: PaintComposite*'s list, mode by mode.
                    let composite_bounded = match mode {
                        CompositeMode::Clear => true,
                        CompositeMode::Src | CompositeMode::SrcOut => s,
                        CompositeMode::Dest | CompositeMode::DestOut => b,
                        CompositeMode::SrcIn | CompositeMode::DestIn => s || b,
                        _ => s && b,
                    };
                    (
                        any(&survey.exposed),
                        composite_bounded,
                        union(
                            child_extent(&survey, source),
                            child_extent(&survey, backdrop),
                        ),
                    )
                }
                Paint::Refused(_) => (false, true, None),
                // The transform family: the child's, through the transform.
                _ => {
                    let child = children.first().copied();
                    let extent = match (child, transform_of(paint, face.deltas())) {
                        (Some(child), Some(matrix)) => {
                            child_extent(&survey, &child).map(|rect| mapped(matrix, rect))
                        }
                        _ => None,
                    };
                    (
                        child.is_some_and(|c| survey.exposed.get(&c).copied().unwrap_or(false)),
                        child.is_none_or(|c| survey.bounded.get(&c).copied().unwrap_or(true)),
                        extent,
                    )
                }
            };
            survey.exposed.insert(id, exposed);
            survey.bounded.insert(id, bounded);
            survey.extent.insert(id, extent);
            // How deep this node's drawing nests forms: a child at a level
            // more where it is a form of its own, and a construct's groups as
            // the walk writes them.
            let used = |child: &PaintId| survey.nested(*child);
            let height = match paint {
                Paint::Solid { .. } | Paint::Refused(_) => 0,
                // A translucent colour line's alphas are a soft mask's group,
                // counted for every gradient as the most one nests.
                Paint::LinearGradient { .. }
                | Paint::RadialGradient { .. }
                | Paint::SweepGradient { .. } => 1,
                Paint::Composite {
                    source,
                    mode,
                    backdrop,
                } => match construct(*mode) {
                    Construct::Nothing => 0,
                    Construct::One(Side::Source) => used(source),
                    Construct::One(Side::Backdrop) => used(backdrop),
                    Construct::Over { .. } | Construct::SourceOver => {
                        used(source).max(used(backdrop))
                    }
                    // The kept paint in a group of its own under a soft mask
                    // of the other's group.
                    Construct::Masked { .. } => 1 + used(source).max(used(backdrop)),
                    // An isolated group holding the backdrop and the source's
                    // own group.
                    Construct::Blend(_) => (1 + used(backdrop)).max(2 + used(source)),
                },
                _ => children.iter().map(used).max().unwrap_or(0),
            };
            survey.height.insert(id, height);
            if survey.shared(id) && height < MAX_NESTED_FORMS {
                survey.formed.insert(id);
            }
        }
        survey
    }

    /// How many levels of forms drawing node `id` nests where its parent
    /// draws it: its own forms', and one more for a node that is a form.
    fn nested(&self, id: PaintId) -> usize {
        self.height.get(&id).copied().unwrap_or(0) + usize::from(self.formed.contains(&id))
    }

    fn bounded(&self, id: PaintId) -> bool {
        self.bounded.get(&id).copied().unwrap_or(false)
    }

    fn extent(&self, id: PaintId) -> Option<[f64; 4]> {
        self.extent.get(&id).copied().flatten()
    }

    /// Whether a node may be written once as a form its parents draw: it has
    /// several, and paints nothing outside its own outlines, so what it draws
    /// does not depend on where it is drawn. It is one where its form nests
    /// within [`MAX_NESTED_FORMS`] ([`Survey::formed`]).
    fn shared(&self, id: PaintId) -> bool {
        self.parents.get(&id).copied().unwrap_or(0) > 1
            && !self.exposed.get(&id).copied().unwrap_or(true)
    }
}

/// One glyph's version 1 graph being written.
struct Walk<'w, 'a> {
    face: &'w ColourFace<'a>,
    builder: &'w mut DocumentBuilder,
    resource: &'w [u8],
    glyph: u16,
    graph: &'w PaintGraph,
    survey: &'w Survey,
    /// Each shared node's form, by node, once written.
    forms: BTreeMap<PaintId, Vec<u8>>,
    /// Paints walked so far.
    drawn: usize,
    /// Resources this walk has named so far: shadings, forms and states.
    made: usize,
    /// Why the glyph cannot be drawn from its graph, once something says so.
    failed: Option<ColourWarning>,
}

impl Walk<'_, '_> {
    fn fail(&mut self, warning: ColourWarning) {
        if self.failed.is_none() {
            self.failed = Some(warning);
        }
    }

    /// A resource name no other resource of the face has: the face's own
    /// name, the glyph, `kind` and a count this walk keeps.
    fn fresh(&mut self, kind: &str) -> Vec<u8> {
        let mut name = self.resource.to_vec();
        name.extend_from_slice(format!(".g{}{kind}{}", self.glyph, self.made).as_bytes());
        self.made += 1;
        name
    }

    /// Writes node `id` into `out`; `clip` is the box of the region it paints
    /// inside, in its own space, which a solid fills.
    fn paint(&mut self, out: &mut Vec<u8>, id: PaintId, clip: Option<[f64; 4]>) {
        if self.failed.is_some() {
            return;
        }
        self.drawn += 1;
        if self.drawn > MAX_DRAWN_PAINTS {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return;
        }
        if self.survey.formed.contains(&id) {
            if let Some(name) = self.form(id) {
                crate::form_data::write_name(out, &name);
                out.extend_from_slice(b" Do\n");
            }
            return;
        }
        self.inline(out, id, clip);
    }

    /// Node `id`'s own operators.
    fn inline(&mut self, out: &mut Vec<u8>, id: PaintId, clip: Option<[f64; 4]>) {
        let Some(paint) = self.graph.paint(id) else {
            return;
        };
        match paint {
            Paint::Layers(layers) => {
                // *Format 1: PaintColrLayers*: bottom first, each composited
                // source-over, which is drawing them in turn.
                for layer in layers.clone() {
                    self.paint(out, layer, clip);
                }
            }
            Paint::Solid { colour, .. } => {
                // Its one field, the alpha, at the instance the face is
                // drawn at.
                let alpha = paint.fields_at(self.face.deltas())[0];
                self.solid(out, *colour, alpha, clip);
            }
            Paint::Glyph { glyph, paint } => {
                let child = *paint;
                let Some(outline) = self.face.outline(*glyph).filter(|o| !o.is_empty()) else {
                    // An empty outline clips everything away.
                    return;
                };
                out.extend_from_slice(b"q\n");
                path(out, &outline);
                // *Filling shapes*: the outline as a clip, under the nonzero
                // rule `glyf` and `CFF ` outlines are filled by.
                out.extend_from_slice(b"W n\n");
                self.paint(out, child, box_of(&outline));
                out.extend_from_slice(b"Q\n");
            }
            // *Re-use using PaintColrGlyph*: "a continuation of the graph",
            // so the named glyph's own clip box does not apply.
            Paint::ColrGlyph { paint, .. } => self.paint(out, *paint, clip),
            Paint::Composite {
                source,
                mode,
                backdrop,
            } => {
                let (source, mode, backdrop) = (*source, *mode, *backdrop);
                self.composite(out, id, [source, backdrop], mode, clip);
            }
            // Named by the reader's warning; the rest of the graph is drawn.
            Paint::Refused(_) => {}
            Paint::LinearGradient { .. }
            | Paint::RadialGradient { .. }
            | Paint::SweepGradient { .. } => self.gradient(out, id, clip),
            transformed => {
                let child = transformed.children().first().copied();
                let Some(child) = child else {
                    return;
                };
                let matrix = transform_of(transformed, self.face.deltas());
                let inverse = matrix.and_then(affine::invert);
                let (Some(matrix), Some(inverse)) = (matrix, inverse) else {
                    self.face
                        .warn(ColourWarning::TransformUnusable { glyph: self.glyph });
                    return;
                };
                out.extend_from_slice(b"q\n");
                operator(out, &matrix, b"cm");
                self.paint(out, child, clip.map(|rect| mapped(inverse, rect)));
                out.extend_from_slice(b"Q\n");
            }
        }
    }

    /// *Format 2: PaintSolid*: the clip region filled in the palette colour,
    /// its alpha the entry's over 255 times the paint's, clamped to `[0, 1]`
    /// (*Colors and solid color fills*); a foreground fill sets no colour.
    fn solid(
        &mut self,
        out: &mut Vec<u8>,
        colour: ColourIndex,
        alpha: f64,
        clip: Option<[f64; 4]>,
    ) {
        let Some(rect) = clip else {
            return;
        };
        // `alpha` is the `F2DOT14`'s integer, at the instance the face is
        // drawn at.
        let paint_alpha = (alpha / 16384.0).clamp(0.0, 1.0);
        let (components, entry_alpha) = match colour {
            ColourIndex::Foreground => (None, 1.0),
            ColourIndex::Palette(entry) => {
                let rgba = self
                    .face
                    .cpal
                    .as_ref()
                    .and_then(|cpal| cpal.colour(self.face.palette, entry));
                let Some(rgba) = rgba else {
                    self.fail(ColourWarning::PaletteEntryMissing {
                        glyph: self.glyph,
                        entry,
                    });
                    return;
                };
                (
                    Some([rgba.red, rgba.green, rgba.blue]),
                    f64::from(rgba.alpha) / 255.0,
                )
            }
        };
        self.fill(out, components, entry_alpha * paint_alpha, rect);
    }

    /// The rectangle `rect` filled in `components`, or in the text's colour
    /// for `None`, at `alpha` in `[0, 1]`.
    fn fill(&mut self, out: &mut Vec<u8>, components: Option<[u8; 3]>, alpha: f64, rect: [f64; 4]) {
        // Eight bits, as every alpha this engine composites with.
        let alpha = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        out.extend_from_slice(b"q\n");
        if alpha < 255 {
            let Some(state) = self
                .face
                .alpha_state(self.builder, self.resource, self.glyph, alpha)
            else {
                self.fail(ColourWarning::TransparencyForbidden { glyph: self.glyph });
                return;
            };
            crate::form_data::write_name(out, &state);
            out.extend_from_slice(b" gs\n");
        }
        if let Some(components) = components {
            rgb(out, components);
        }
        operator(out, &rect_operands(rect), b"re");
        out.extend_from_slice(b"f\nQ\n");
    }

    /// A colour line resolved against the palette (*Color lines*): each
    /// stop's entry looked up, its alpha the entry's over 255 times the
    /// stop's, clamped to `[0, 1]` (*Color references, ColorStop and
    /// ColorLine*), and the stops in offset order, those of one offset in the
    /// order the font gives them. `None`, failing the glyph, for an entry the
    /// palette lacks and for the text's own colour.
    fn line(&mut self, line: &ColourLine) -> Option<Line> {
        let mut stops = Vec::with_capacity(line.stops.len());
        for stop in &line.stops {
            let entry = match stop.colour {
                ColourIndex::Palette(entry) => entry,
                ColourIndex::Foreground => {
                    self.fail(ColourWarning::ForegroundStop { glyph: self.glyph });
                    return None;
                }
            };
            let rgba = self
                .face
                .cpal
                .as_ref()
                .and_then(|cpal| cpal.colour(self.face.palette, entry));
            let Some(rgba) = rgba else {
                self.fail(ColourWarning::PaletteEntryMissing {
                    glyph: self.glyph,
                    entry,
                });
                return None;
            };
            // The `F2DOT14`s' integers, at the instance the face is drawn at.
            let [offset, alpha] = stop.fields_at(self.face.deltas()).map(|raw| raw / 16384.0);
            stops.push(LineStop {
                offset,
                rgb: [rgba.red, rgba.green, rgba.blue],
                alpha: f64::from(rgba.alpha) / 255.0 * alpha.clamp(0.0, 1.0),
            });
        }
        // A stable sort: stops of one offset keep the font's order, which
        // decides which of them stands below the offset and which at it.
        crate::sort::by(&mut stops, |a, b| a.offset.total_cmp(&b.offset));
        Some(Line {
            extend: line.extend,
            stops,
        })
    }

    /// *Formats 4 to 9*: gradient node `id` over the region `clip` boxes, as
    /// the design's construct — an axial shading for a linear gradient, a
    /// radial one for a radial gradient and a function-based one for a sweep,
    /// each reaching across the region, its function the colour line
    /// ([`line_program`]) — under a luminosity soft mask whose group paints
    /// the same geometry in grey with the line's alphas, where a stop is
    /// translucent (11.6.5.1).
    ///
    /// A line with no stop is transparent black and paints nothing; one with
    /// one stop is that stop's colour, a fill; an ill-formed one paints
    /// nothing and is named.
    fn gradient(&mut self, out: &mut Vec<u8>, id: PaintId, clip: Option<[f64; 4]>) {
        let graph = self.graph;
        let Some(paint) = graph.paint(id) else {
            return;
        };
        let format = paint.format().unwrap_or(0);
        let (Paint::LinearGradient { line, .. }
        | Paint::RadialGradient { line, .. }
        | Paint::SweepGradient { line, .. }) = paint
        else {
            return;
        };
        let Some(region) = clip.filter(is_area) else {
            return;
        };
        let Some(line) = self.line(line) else {
            return;
        };
        let (Some(first), Some(last)) = (line.stops.first().copied(), line.stops.last().copied())
        else {
            // *Color lines*: "transparent black is used for the entire color
            // line".
            return;
        };
        if line.stops.len() == 1 {
            // "that color is used for the entire color line".
            self.fill(out, Some(first.rgb), first.alpha, region);
            return;
        }
        let ill_formed = ColourWarning::GradientIllFormed {
            glyph: self.glyph,
            format,
        };
        // "if all color stops have the same offset … and the extend mode is
        // repeat or reflect, the color line is ill-formed".
        if first.offset == last.offset && line.extend != Extend::Pad {
            self.face.warn(ill_formed);
            return;
        }
        let Some(geometry) = Geometry::of(paint, &line, region, self.face.deltas()) else {
            self.face.warn(ill_formed);
            return;
        };
        let translucent = line.stops.iter().any(|stop| stop.alpha < 1.0);
        if translucent && forbids_transparency(self.builder) {
            self.fail(ColourWarning::TransparencyForbidden { glyph: self.glyph });
            return;
        }
        let Some(colour) = self.shading(&geometry, region, &line, false) else {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return;
        };
        let state = if translucent {
            let Some(state) = self.alpha_mask(&geometry, region, &line) else {
                self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
                return;
            };
            Some(state)
        } else {
            None
        };
        out.extend_from_slice(b"q\n");
        if let Some(state) = state {
            crate::form_data::write_name(out, &state);
            out.extend_from_slice(b" gs\n");
        }
        crate::form_data::write_name(out, &colour);
        out.extend_from_slice(b" sh\nQ\n");
    }

    /// The shading `geometry` paints across `region` with the colour line's
    /// colours, or with its alphas in grey for `alphas`, registered under a
    /// name of its own; `None` where the builder refuses it — a line past
    /// what one calculator holds.
    fn shading(
        &mut self,
        geometry: &Geometry,
        region: [f64; 4],
        line: &Line,
        alphas: bool,
    ) -> Option<Vec<u8>> {
        let mut program = geometry.position(line);
        program.extend(line_program(line, alphas));
        let (color_space, outputs) = if alphas {
            (DeviceSpace::Gray, 1)
        } else {
            (DeviceSpace::Rgb, 3)
        };
        let range = vec![[0.0, 1.0]; outputs];
        let shading = match *geometry {
            Geometry::Axial { coords, .. } => Shading::Axial {
                color_space,
                coords,
                function: Function::Calculator {
                    domain: vec![[0.0, 1.0]],
                    range,
                    program,
                },
                extend: (true, true),
            },
            Geometry::Radial { coords, .. } => Shading::Radial {
                color_space,
                coords,
                function: Function::Calculator {
                    domain: vec![[0.0, 1.0]],
                    range,
                    program,
                },
                extend: (true, true),
            },
            Geometry::Sweep { .. } => Shading::FunctionBased {
                color_space,
                domain: [region[0], region[2], region[1], region[3]],
                function: Function::Calculator {
                    domain: vec![[region[0], region[2]], [region[1], region[3]]],
                    range,
                    program,
                },
            },
        };
        let name = self.fresh("s");
        self.builder.add_shading(&name, &shading).then_some(name)
    }

    /// The `/ExtGState` whose luminosity soft mask is the colour line's
    /// alphas over `geometry`: a form that is an isolated `DeviceGray` group
    /// painting the alphas' shading, read against a black backdrop, `/BC
    /// [0]`, so that outside what it paints nothing shows (11.6.5.1). The
    /// mask's group is placed in the space the state is set in, which is the
    /// gradient's.
    fn alpha_mask(
        &mut self,
        geometry: &Geometry,
        region: [f64; 4],
        line: &Line,
    ) -> Option<Vec<u8>> {
        let alphas = self.shading(geometry, region, line, true)?;
        let mut content = Vec::new();
        crate::form_data::write_name(&mut content, &alphas);
        content.extend_from_slice(b" sh\n");
        let form = self.fresh("m");
        let registered = self.builder.add_form(
            &form,
            &FormXObject {
                bbox: region,
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Gray,
                    isolated: true,
                    knockout: false,
                }),
                content: &content,
            },
        );
        if !registered {
            return None;
        }
        let state = self.fresh("k");
        self.builder
            .add_ext_gstate(
                &state,
                &ExtGState {
                    soft_mask: Some(StateMask::Group {
                        kind: MaskKind::Luminosity,
                        form: &form,
                        backdrop: Some(&[0.0]),
                        transfer: None,
                    }),
                    ..ExtGState::default()
                },
            )
            .then_some(state)
    }

    /// *Format 32: PaintComposite*: `[source, backdrop]` composited by
    /// `mode` over the region `clip` boxes — or, inside a shared form, the
    /// composite's own extent — as the design's construct for the mode
    /// ([`construct`]).
    ///
    /// The result is painted onto what is below it source-over, as every
    /// paint is, so a mode that keeps one paint or puts one over the other
    /// draws them where it stands; one that masks a paint by the other's
    /// alpha draws the paint, in an isolated group of its own, under an
    /// `/S /Alpha` soft mask of the other's group, through `1 − x` for the
    /// `OUT` modes; and one that blends draws an isolated group of its own
    /// holding the backdrop and then the source's group under the `/BM`. A
    /// mode the transparency model cannot express is drawn source-over and
    /// named.
    fn composite(
        &mut self,
        out: &mut Vec<u8>,
        id: PaintId,
        [source, backdrop]: [PaintId; 2],
        mode: CompositeMode,
        clip: Option<[f64; 4]>,
    ) {
        let pick = |side: Side| match side {
            Side::Source => source,
            Side::Backdrop => backdrop,
        };
        let construct = construct(mode);
        match construct {
            Construct::Nothing => {}
            Construct::One(side) => self.paint(out, pick(side), clip),
            Construct::Over { below } => {
                let above = match below {
                    Side::Source => backdrop,
                    Side::Backdrop => source,
                };
                self.paint(out, pick(below), clip);
                self.paint(out, above, clip);
            }
            Construct::SourceOver => {
                self.face.warn(ColourWarning::CompositeDrawnSourceOver {
                    glyph: self.glyph,
                    mode,
                });
                self.paint(out, backdrop, clip);
                self.paint(out, source, clip);
            }
            Construct::Masked { .. } | Construct::Blend(_) => {
                if forbids_transparency(self.builder) {
                    self.fail(ColourWarning::TransparencyForbidden { glyph: self.glyph });
                    return;
                }
                // Nothing to group inside: a composite of fills no outline
                // bounds paints nothing, as such a fill does.
                let Some(region) = clip.or_else(|| self.survey.extent(id)).filter(is_area) else {
                    return;
                };
                match construct {
                    Construct::Masked { kept, inverted } => {
                        let mask = match kept {
                            Side::Source => backdrop,
                            Side::Backdrop => source,
                        };
                        self.masked(out, pick(kept), mask, inverted, region);
                    }
                    Construct::Blend(blend) => {
                        self.blended(out, [source, backdrop], mode, blend, region);
                    }
                    _ => {}
                }
            }
        }
    }

    /// `kept` drawn in a group of its own under an `/S /Alpha` soft mask of
    /// `mask`'s group — through 11.6.5.2's `/TR` of `1 − x` where `inverted`
    /// — over `region`.
    fn masked(
        &mut self,
        out: &mut Vec<u8>,
        kept: PaintId,
        mask: PaintId,
        inverted: bool,
        region: [f64; 4],
    ) {
        let Some(mask_form) = self.group_form(mask, region) else {
            return;
        };
        let Some(kept_form) = self.group_form(kept, region) else {
            return;
        };
        // 7.10.3: `C0 + x^1 (C1 − C0)` from 1 to 0, which is `1 − x`.
        let complement = Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![1.0],
            c1: vec![0.0],
            n: 1.0,
        };
        let state = self.fresh("k");
        let registered = self.builder.add_ext_gstate(
            &state,
            &ExtGState {
                soft_mask: Some(StateMask::Group {
                    kind: MaskKind::Alpha,
                    form: &mask_form,
                    backdrop: None,
                    transfer: inverted.then_some(&complement),
                }),
                ..ExtGState::default()
            },
        );
        if !registered {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return;
        }
        out.extend_from_slice(b"q\n");
        crate::form_data::write_name(out, &state);
        out.extend_from_slice(b" gs\n");
        crate::form_data::write_name(out, &kept_form);
        out.extend_from_slice(b" Do\nQ\n");
    }

    /// `[source, backdrop]` blended by `blend`, the blend mode composite mode
    /// `mode` names, in an isolated group of their own over `region`: the
    /// backdrop drawn, then the source's own group drawn under the `/BM`,
    /// which 11.3.5 applies to the group as one object.
    fn blended(
        &mut self,
        out: &mut Vec<u8>,
        [source, backdrop]: [PaintId; 2],
        mode: CompositeMode,
        blend: BlendMode,
        region: [f64; 4],
    ) {
        let Some(source_form) = self.group_form(source, region) else {
            return;
        };
        let Some(state) = self
            .face
            .blend_state(self.builder, self.resource, mode, blend)
        else {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return;
        };
        let mut content = Vec::new();
        self.paint(&mut content, backdrop, Some(region));
        if self.failed.is_some() {
            return;
        }
        content.extend_from_slice(b"q\n");
        crate::form_data::write_name(&mut content, &state);
        content.extend_from_slice(b" gs\n");
        crate::form_data::write_name(&mut content, &source_form);
        content.extend_from_slice(b" Do\nQ\n");
        let Some(group) = self.form_of(&content, region) else {
            return;
        };
        crate::form_data::write_name(out, &group);
        out.extend_from_slice(b" Do\n");
    }

    /// Node `id` drawn over `region` in an isolated transparency group of its
    /// own, registered as a form: its name, or `None` where drawing it failed
    /// the glyph or the builder refused the form.
    fn group_form(&mut self, id: PaintId, region: [f64; 4]) -> Option<Vec<u8>> {
        let mut content = Vec::new();
        self.paint(&mut content, id, Some(region));
        if self.failed.is_some() {
            return None;
        }
        self.form_of(&content, region)
    }

    /// `content` registered as a form that is an isolated, non-knockout
    /// transparency group in the page's colour space (11.6.6), over `region`;
    /// `None`, failing the glyph, where the builder refuses it.
    fn form_of(&mut self, content: &[u8], region: [f64; 4]) -> Option<Vec<u8>> {
        let name = self.fresh("f");
        let registered = self.builder.add_form(
            &name,
            &FormXObject {
                bbox: region,
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Rgb,
                    isolated: true,
                    knockout: false,
                }),
                content,
            },
        );
        if !registered {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return None;
        }
        Some(name)
    }

    /// The name of shared node `id`'s form, written and registered with the
    /// builder the first time a path reaches it: its own operators in its own
    /// space, its `/BBox` its outlines' box.
    fn form(&mut self, id: PaintId) -> Option<Vec<u8>> {
        if let Some(name) = self.forms.get(&id) {
            return Some(name.clone());
        }
        let Some(bbox) = self.survey.extent(id).filter(is_area) else {
            // Nothing to draw inside: a shared node of empty outlines.
            return None;
        };
        let mut content = Vec::new();
        self.inline(&mut content, id, None);
        if self.failed.is_some() {
            return None;
        }
        let mut name = self.resource.to_vec();
        name.extend_from_slice(format!(".g{}n{}", self.glyph, id.0).as_bytes());
        let registered = self.builder.add_form(
            &name,
            &FormXObject {
                bbox,
                matrix: None,
                group: None,
                content: &content,
            },
        );
        if !registered {
            self.fail(ColourWarning::GraphTooLarge { glyph: self.glyph });
            return None;
        }
        self.forms.insert(id, name.clone());
        Some(name)
    }
}

/// One of a composite's two paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Source,
    Backdrop,
}

/// How a composite mode is written (`docs/design/colour-fonts.md`, *Each
/// paint's construct*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Construct {
    /// `COMPOSITE_CLEAR`: nothing.
    Nothing,
    /// `COMPOSITE_SRC` and `COMPOSITE_DEST`: the one paint the mode keeps.
    One(Side),
    /// `COMPOSITE_SRC_OVER` and `COMPOSITE_DEST_OVER`: both, `below` first.
    Over { below: Side },
    /// The `IN` and `OUT` modes: `kept` under an alpha soft mask of the
    /// other, `inverted` for `OUT`.
    Masked { kept: Side, inverted: bool },
    /// The fifteen blend modes, each ISO 32000-2's `/BM` of the same name.
    Blend(BlendMode),
    /// `COMPOSITE_SRC_ATOP`, `COMPOSITE_DEST_ATOP`, `COMPOSITE_XOR` and
    /// `COMPOSITE_PLUS`, each a sum of two terms 11.3.3's formula has no
    /// spelling for: drawn source-over and named.
    SourceOver,
}

/// The construct `mode` is written as: W3C Compositing Level 1's
/// Porter-Duff operators (section 9) by their two fractions, and its blend
/// modes (section 10), which ISO 32000-2's Tables 134 and 135 define alike.
fn construct(mode: CompositeMode) -> Construct {
    use CompositeMode as M;
    let blend = Construct::Blend;
    match mode {
        M::Clear => Construct::Nothing,
        M::Src => Construct::One(Side::Source),
        M::Dest => Construct::One(Side::Backdrop),
        M::SrcOver => Construct::Over {
            below: Side::Backdrop,
        },
        M::DestOver => Construct::Over {
            below: Side::Source,
        },
        M::SrcIn => Construct::Masked {
            kept: Side::Source,
            inverted: false,
        },
        M::DestIn => Construct::Masked {
            kept: Side::Backdrop,
            inverted: false,
        },
        M::SrcOut => Construct::Masked {
            kept: Side::Source,
            inverted: true,
        },
        M::DestOut => Construct::Masked {
            kept: Side::Backdrop,
            inverted: true,
        },
        M::SrcAtop | M::DestAtop | M::Xor | M::Plus => Construct::SourceOver,
        M::Screen => blend(BlendMode::Screen),
        M::Overlay => blend(BlendMode::Overlay),
        M::Darken => blend(BlendMode::Darken),
        M::Lighten => blend(BlendMode::Lighten),
        M::ColorDodge => blend(BlendMode::ColorDodge),
        M::ColorBurn => blend(BlendMode::ColorBurn),
        M::HardLight => blend(BlendMode::HardLight),
        M::SoftLight => blend(BlendMode::SoftLight),
        M::Difference => blend(BlendMode::Difference),
        M::Exclusion => blend(BlendMode::Exclusion),
        M::Multiply => blend(BlendMode::Multiply),
        M::HslHue => blend(BlendMode::Hue),
        M::HslSaturation => blend(BlendMode::Saturation),
        M::HslColor => blend(BlendMode::Color),
        M::HslLuminosity => blend(BlendMode::Luminosity),
    }
}

/// One stop of a colour line, resolved against the palette.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LineStop {
    /// `stopOffset`.
    offset: f64,
    /// The palette entry's colour, sRGB-encoded as `CPAL` writes it.
    rgb: [u8; 3],
    /// The entry's alpha times the stop's, in `[0, 1]`.
    alpha: f64,
}

impl LineStop {
    /// The colour as the encoded components a calculator leaves.
    fn encoded(&self) -> [f64; 3] {
        self.rgb.map(|c| f64::from(c) / 255.0)
    }

    /// The colour in linear light with the alpha multiplied into each
    /// component: what the CPAL chapter's *Interpolation of colors*
    /// interpolates, "after applying the inverse sRGB transfer function".
    fn premultiplied(&self) -> [f64; 3] {
        self.encoded()
            .map(|c| tinker_pdf_color::srgb_decode(c) * self.alpha)
    }
}

/// A colour line, resolved: its extend and its stops in offset order.
struct Line {
    extend: Extend,
    stops: Vec<LineStop>,
}

/// How far past the region's own positions a repeating or reflecting radial
/// gradient's circles are taken, in periods of its colour line, where the
/// family's geometry bounds them no closer: the bound `epub/svg.rs` holds a
/// spread gradient to, for its reason — past it a period is finer than any
/// pixel, and the shading pads with what it reached.
const SPREAD_PERIODS: f64 = (1u64 << 20) as f64;

/// A gradient's geometry, as the shading that paints it.
enum Geometry {
    /// An axial shading's `/Coords`, and the positions on the colour line its
    /// two ends stand for.
    Axial { coords: [f64; 4], range: [f64; 2] },
    /// A radial shading's two circles, and the positions their parameter's
    /// two ends stand for.
    Radial { coords: [f64; 6], range: [f64; 2] },
    /// A sweep's centre, and its start and end angles in degrees,
    /// counter-clockwise from the positive x axis.
    Sweep {
        centre: [f64; 2],
        start: f64,
        end: f64,
    },
}

impl Geometry {
    /// The shading that paints `paint` across `region` with `line`, its
    /// fields at the instance `deltas` reads where the face is drawn at one
    /// ([`Paint::fields_at`]), or `None` where the chapter calls the gradient
    /// ill-formed.
    fn of(
        paint: &Paint,
        line: &Line,
        region: [f64; 4],
        deltas: Option<&ColrDeltas<'_>>,
    ) -> Option<Geometry> {
        let first = line.stops.first()?.offset;
        let last = line.stops.last()?.offset;
        let corners = [
            [region[0], region[1]],
            [region[2], region[1]],
            [region[2], region[3]],
            [region[0], region[3]],
        ];
        // Each field in its own units, in the order its format numbers it.
        let fields = paint.fields_at(deltas);
        let field = |at: usize| fields.get(at).copied().unwrap_or(0.0);
        let point = |at: usize| [field(at), field(at + 1)];
        match paint {
            Paint::LinearGradient { .. } => {
                let (p0, p1, p2) = (point(0), point(2), point(4));
                // *Linear gradients*: the colour is constant along lines
                // parallel to `p0p2`, so a point's position on the line is
                // its offset along the normal `n` of `p0p2` over `p0p1`'s.
                // At the default, font units are integers, so `v·n` is
                // exact: zero is `p0p1` or `p0p2` of no length, or the two
                // parallel, which the clause makes ill-formed.
                let v = [p1[0] - p0[0], p1[1] - p0[1]];
                let n = [p0[1] - p2[1], p2[0] - p0[0]];
                let vn = v[0] * n[0] + v[1] * n[1];
                let nn = n[0] * n[0] + n[1] * n[1];
                if vn == 0.0 || nn == 0.0 {
                    return None;
                }
                // The axis `p0` to `p3`: `p0p1` projected onto the normal,
                // which is the point the clause's projection finds.
                let axis = [n[0] * vn / nn, n[1] * vn / nn];
                let along = |p: &[f64; 2]| ((p[0] - p0[0]) * n[0] + (p[1] - p0[1]) * n[1]) / vn;
                let (low, high) = corners
                    .iter()
                    .map(along)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), s| {
                        (low.min(s), high.max(s))
                    });
                // The axis reaches across the whole region, so `/Extend`
                // decides nothing inside it and the calculator's own extend
                // decides everything.
                if !low.is_finite() || !high.is_finite() || high <= low {
                    return None;
                }
                let at = |s: f64| [p0[0] + s * axis[0], p0[1] + s * axis[1]];
                let (a, b) = (at(low), at(high));
                Some(Geometry::Axial {
                    coords: [a[0], a[1], b[0], b[1]],
                    range: [low, high],
                })
            }
            Paint::RadialGradient { .. } => {
                let (c0, c1) = (point(0), point(3));
                let (r0, r1) = (field(2), field(5));
                // *Radial gradients*: two equal circles, or two of no radius,
                // paint nothing.
                if (c0 == c1 && r0 == r1) || (r0 == 0.0 && r1 == 0.0) {
                    return None;
                }
                let dc = [c1[0] - c0[0], c1[1] - c0[1]];
                let distance = (dc[0] * dc[0] + dc[1] * dc[1]).sqrt();
                let dr = r1 - r0;
                let (mut low, mut high) = match line.extend {
                    // Past the stops a padded line is its end colours, so a
                    // family reaching one unit past each end paints every
                    // point as the whole family would: a point whose circle
                    // lies further out takes the end the shading pads with.
                    Extend::Pad => (first - 1.0, last + 1.0),
                    Extend::Repeat | Extend::Reflect => {
                        circle_bounds(&corners, c0, r0, distance, dr, first, last)
                    }
                };
                // A circle of a negative radius does not exist, so the family
                // starts or ends where the radius reaches zero.
                if dr > 0.0 {
                    low = low.max(-r0 / dr);
                } else if dr < 0.0 {
                    high = high.min(r0 / -dr);
                }
                if high.partial_cmp(&low) != Some(Ordering::Greater) {
                    if dr < 0.0 {
                        low = high - 1.0;
                    } else {
                        high = low + 1.0;
                    }
                }
                if !low.is_finite() || !high.is_finite() {
                    return None;
                }
                let circle =
                    |s: f64| [c0[0] + s * dc[0], c0[1] + s * dc[1], (r0 + s * dr).max(0.0)];
                let (a, b) = (circle(low), circle(high));
                Some(Geometry::Radial {
                    coords: [a[0], a[1], a[2], b[0], b[1], b[2]],
                    range: [low, high],
                })
            }
            Paint::SweepGradient { .. } => {
                // *Formats 8 and 9*: biased by one, 180° a unit, the angles
                // `F2DOT14`s.
                let start = (field(2) / 16384.0 + 1.0) * 180.0;
                let end = (field(3) / 16384.0 + 1.0) * 180.0;
                // "If the color line's extend mode is reflect or repeat and
                // start and end angle are equal, nothing shall be drawn."
                if start == end && line.extend != Extend::Pad {
                    return None;
                }
                Some(Geometry::Sweep {
                    centre: point(0),
                    start,
                    end,
                })
            }
            _ => None,
        }
    }

    /// The calculator fragment that takes what the shading hands its
    /// function — an axial or radial shading's `t` in `[0, 1]`, a
    /// function-based one's `x y` — to the position on `line` there.
    fn position(&self, line: &Line) -> Vec<CalculatorOp> {
        use CalculatorOp::{IfElse, Number, Operator};
        let first = line.stops.first().map_or(0.0, |stop| stop.offset);
        let last = line.stops.last().map_or(0.0, |stop| stop.offset);
        match *self {
            Geometry::Axial { range, .. } | Geometry::Radial { range, .. } => vec![
                Number(range[1] - range[0]),
                Operator("mul"),
                Number(range[0]),
                Operator("add"),
            ],
            Geometry::Sweep { centre, start, end } => {
                // x y → y − cy, x − cx → the angle in [0, 360): 7.10.5's
                // `atan` takes the numerator first. *Sweep gradients* samples
                // the angles 0 to 360, counter-clockwise from the positive x
                // axis, and offset 0 stands at the start angle and 1 at the
                // end, whichever is larger.
                let mut program = vec![
                    Number(centre[1]),
                    Operator("sub"),
                    Operator("exch"),
                    Number(centre[0]),
                    Operator("sub"),
                    Operator("atan"),
                    Number(start),
                    Operator("sub"),
                ];
                if end != start {
                    program.extend([Number(end - start), Operator("div")]);
                } else {
                    // A padded sweep over no angle, which the clause leaves
                    // unstated: read as the limit of a sweep whose end closes
                    // on its start counter-clockwise — the first stop short
                    // of the angle, the last from it on, which a position
                    // below the first offset and one at the last give.
                    program.extend([
                        Operator("dup"),
                        Number(0.0),
                        Operator("lt"),
                        IfElse(
                            vec![Operator("pop"), Number(first - 1.0)],
                            vec![Operator("pop"), Number(last)],
                        ),
                    ]);
                }
                program
            }
        }
    }
}

/// The positions on the colour line the circles of a radial family reach a
/// region at, bounded: the region's corners `corners`, the first circle's
/// centre `c0` and radius `r0`, the centres' distance and the radii's
/// difference `dr`, and the line's first and last offsets, which bound the
/// result to [`SPREAD_PERIODS`] of its period past them.
///
/// A point `p` at most `reach` from `c0` lies on the circle at `s` where
/// `|p − c0 − s·Δc| = r0 + s·dr`, and the triangle inequality puts
/// `s·|Δc| − reach ≤ r0 + s·dr ≤ s·|Δc| + reach` for `s ≥ 0`, and the same
/// with `−s` for `s < 0`; each pair bounds `s` unless `|Δc|` and `dr` cancel.
fn circle_bounds(
    corners: &[[f64; 2]; 4],
    c0: [f64; 2],
    r0: f64,
    distance: f64,
    dr: f64,
    first: f64,
    last: f64,
) -> (f64, f64) {
    let reach = corners
        .iter()
        .map(|p| {
            let (x, y) = (p[0] - c0[0], p[1] - c0[1]);
            (x * x + y * y).sqrt()
        })
        .fold(0.0f64, f64::max);
    let period = last - first;
    // Above zero: s(|Δc| − dr) ≤ reach + r0 where the centres outrun the
    // radii, and s(dr − |Δc|) ≤ reach − r0 where the radii outrun them.
    let above = if distance > dr {
        (reach + r0) / (distance - dr)
    } else if distance < dr {
        (reach - r0) / (dr - distance)
    } else {
        f64::INFINITY
    };
    // Below zero, the same with the family run the other way.
    let below = if distance + dr > 0.0 {
        (reach + r0) / (distance + dr)
    } else if distance + dr < 0.0 {
        (reach - r0) / (-dr - distance)
    } else {
        f64::INFINITY
    };
    let low = (-below.max(0.0)).max(first - SPREAD_PERIODS * period);
    let high = above.max(0.0).min(last + SPREAD_PERIODS * period);
    (low, high)
}

/// The calculator fragment that takes a position `s` on a colour line of at
/// least two stops and leaves the line's colour there, `r g b` encoded as
/// sRGB — or, for `alphas`, its alpha (*Color lines*).
///
/// Its extend first: `EXTEND_PAD` the first stop's value below the first
/// offset and the last stop's at and past the last; `EXTEND_REPEAT` and
/// `EXTEND_REFLECT` folded into the line's interval from its first offset to
/// its last, as `epub/svg.rs`'s [`fold`] folds a CSS ramp's period. Then the
/// stops by `epub/svg.rs`'s [`bisect`], each segment as [`segment`] writes
/// it.
fn line_program(line: &Line, alphas: bool) -> Vec<CalculatorOp> {
    use CalculatorOp::{IfElse, Number, Operator};
    let (Some(first), Some(last)) = (line.stops.first(), line.stops.last()) else {
        return Vec::new();
    };
    let offsets: Vec<f64> = line.stops.iter().map(|stop| stop.offset).collect();
    let search = bisect(&offsets, 0, line.stops.len() - 1, &|at| {
        segment(&line.stops, at, alphas)
    });
    match line.extend {
        Extend::Pad => {
            let mut below = vec![Operator("pop")];
            below.extend(value(first, alphas));
            let mut at_last = vec![Operator("pop")];
            at_last.extend(value(last, alphas));
            vec![
                Operator("dup"),
                Number(first.offset),
                Operator("lt"),
                IfElse(
                    below,
                    vec![
                        Operator("dup"),
                        Number(last.offset),
                        Operator("ge"),
                        IfElse(at_last, search),
                    ],
                ),
            ]
        }
        Extend::Repeat | Extend::Reflect => {
            let mut program = fold(line.extend, first.offset, last.offset - first.offset);
            program.extend(search);
            program
        }
    }
}

/// One stop's value as constants: its encoded colour, or its alpha.
fn value(stop: &LineStop, alphas: bool) -> Vec<CalculatorOp> {
    if alphas {
        vec![CalculatorOp::Number(stop.alpha)]
    } else {
        stop.encoded().map(CalculatorOp::Number).to_vec()
    }
}

/// The calculator fragment of one segment of a colour line, from stop `at`
/// to stop `at + 1`: it takes the position and leaves the colour or the
/// alpha there.
///
/// The CPAL chapter's *Interpolation of colors*, transcribed: the fraction
/// `t` of the way along the segment, the alpha `α = α0 + t·(α1 − α0)`, each
/// linear-light component with its alpha premultiplied interpolated the same
/// way and divided by `α`, and the result re-encoded through IEC 61966-2-1's
/// transfer function. A segment of no width — two stops at one offset — is
/// never reached by the search, and is the second stop's value.
fn segment(stops: &[LineStop], at: usize, alphas: bool) -> Vec<CalculatorOp> {
    use CalculatorOp::{Number, Operator};
    let (Some(a), Some(b)) = (stops.get(at), stops.get(at + 1)) else {
        return Vec::new();
    };
    let width = b.offset - a.offset;
    if width.is_nan() || width <= 0.0 {
        let mut program = vec![Operator("pop")];
        program.extend(value(b, alphas));
        return program;
    }
    // u → t.
    let mut program = vec![
        Number(a.offset),
        Operator("sub"),
        Number(width),
        Operator("div"),
    ];
    if alphas {
        program.extend([
            Number(b.alpha - a.alpha),
            Operator("mul"),
            Number(a.alpha),
            Operator("add"),
        ]);
        return program;
    }
    // t → t α.
    program.extend([
        Operator("dup"),
        Number(b.alpha - a.alpha),
        Operator("mul"),
        Number(a.alpha),
        Operator("add"),
    ]);
    let (from, to) = (a.premultiplied(), b.premultiplied());
    for channel in 0..3 {
        // t α → t α c, the channel's premultiplied value over α, encoded,
        // then rolled under: c t α.
        program.extend([
            Number(1.0),
            Operator("index"),
            Number(to[channel] - from[channel]),
            Operator("mul"),
            Number(from[channel]),
            Operator("add"),
            Number(1.0),
            Operator("index"),
            Operator("div"),
        ]);
        program.extend(encoded());
        program.extend([Number(3.0), Number(1.0), Operator("roll")]);
    }
    // r g b t α → r g b.
    program.extend([Operator("pop"), Operator("pop")]);
    program
}

/// IEC 61966-2-1's transfer function as a calculator fragment, linear near
/// zero as `tinker_pdf_color::srgb_transfer` is: a linear-light component to
/// its encoded value.
fn encoded() -> Vec<CalculatorOp> {
    use CalculatorOp::{IfElse, Number, Operator};
    vec![
        Operator("dup"),
        Number(0.003_130_8),
        Operator("le"),
        IfElse(
            vec![Number(12.92), Operator("mul")],
            vec![
                Number(1.0 / 2.4),
                Operator("exp"),
                Number(1.055),
                Operator("mul"),
                Number(0.055),
                Operator("sub"),
            ],
        ),
    ]
}

/// The matrix a transform-family paint applies to its child, `None` for any
/// other paint and for one that is no number.
///
/// *Formats 12 to 31*: `Affine2x3`'s `xx yx xy yy dx dy` as `cm`'s `a b c d e
/// f`; a rotation by θ, 180° per 1.0 counter-clockwise, `[cos θ, sin θ, −sin
/// θ, cos θ, 0, 0]`; a skew by φ along x and ψ along y `[1, tan ψ, −tan φ, 1,
/// 0, 0]`; each around-centre form between a translation to the centre and
/// its inverse. Each field is read at the instance `deltas` reads where the
/// face is drawn at one ([`Paint::fields_at`]).
fn transform_of(paint: &Paint, deltas: Option<&ColrDeltas<'_>>) -> Option<[f64; 6]> {
    // Each field in its own units, in the order its format numbers it: an
    // `F2DOT14` or a `Fixed` its integer, a coordinate in font units.
    let fields = paint.fields_at(deltas);
    let field = |at: usize| fields.get(at).copied().unwrap_or(0.0);
    let f2 = |at: usize| field(at) / 16384.0;
    // A centre's two fields follow the format's own, where it has one.
    let centre_at =
        |at: usize, centre: &Option<[i16; 2]>| centre.map(|_| [field(at), field(at + 1)]);
    let (matrix, centre) = match paint {
        Paint::Transform { .. } => {
            let [xx, yx, xy, yy, dx, dy] = [0, 1, 2, 3, 4, 5].map(|at| field(at) / 65536.0);
            ([xx, yx, xy, yy, dx, dy], None)
        }
        Paint::Translate { .. } => ([1.0, 0.0, 0.0, 1.0, field(0), field(1)], None),
        Paint::Scale { centre, .. } => ([f2(0), 0.0, 0.0, f2(1), 0.0, 0.0], centre_at(2, centre)),
        Paint::ScaleUniform { centre, .. } => {
            let s = f2(0);
            ([s, 0.0, 0.0, s, 0.0, 0.0], centre_at(1, centre))
        }
        Paint::Rotate { centre, .. } => (affine::rotation(f2(0) * 180.0), centre_at(1, centre)),
        Paint::Skew { centre, .. } => (
            [
                1.0,
                affine::tangent(f2(1) * 180.0),
                -affine::tangent(f2(0) * 180.0),
                1.0,
                0.0,
                0.0,
            ],
            centre_at(2, centre),
        ),
        _ => return None,
    };
    let matrix = match centre {
        Some([cx, cy]) => {
            // To the centre's origin, the transform, and back.
            affine::concat(
                affine::concat([1.0, 0.0, 0.0, 1.0, -cx, -cy], matrix),
                [1.0, 0.0, 0.0, 1.0, cx, cy],
            )
        }
        None => matrix,
    };
    matrix.iter().all(|v| v.is_finite()).then_some(matrix)
}

/// A `ClipBox` as a rectangle, at the instance `deltas` reads where the face
/// is drawn at one ([`ClipBox::fields_at`]).
fn clip_rect(clip: ClipBox, deltas: Option<&ColrDeltas<'_>>) -> [f64; 4] {
    if deltas.is_some() {
        return clip.fields_at(deltas);
    }
    [
        f64::from(clip.x_min),
        f64::from(clip.y_min),
        f64::from(clip.x_max),
        f64::from(clip.y_max),
    ]
}

/// `re`'s operands for a rectangle `[x0 y0 x1 y1]`.
fn rect_operands(rect: [f64; 4]) -> [f64; 4] {
    [rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]]
}

/// An image XObject drawn over the rectangle `[x0 y0 x1 y1]`: 8.9.4's unit
/// square taken there by `cm`.
fn place_image(out: &mut Vec<u8>, name: &[u8], rect: [f64; 4]) {
    out.extend_from_slice(b"q\n");
    operator(
        out,
        &[
            rect[2] - rect[0],
            0.0,
            0.0,
            rect[3] - rect[1],
            rect[0],
            rect[1],
        ],
        b"cm",
    );
    crate::form_data::write_name(out, name);
    out.extend_from_slice(b" Do\nQ\n");
}

/// An `SVG ` glyph's `<image>`, from a `data:` URL: the one source a
/// document inside a font can name.
#[cfg(feature = "svg")]
fn data_image(href: &str) -> Option<Vec<u8>> {
    let scheme = href.get(..5)?;
    if !scheme.eq_ignore_ascii_case("data:") {
        return None;
    }
    crate::standalone::data_url(href)
}

/// The box of everything a scene draws, in its own coordinates: each path's
/// points — control points among them, which hold its curves — widened by its
/// stroke's reach, each image's rectangle through its matrix, and every
/// group's nodes; `None` for a scene that draws nothing.
#[cfg(feature = "svg")]
fn scene_bounds(nodes: &[tinker_pdf_svg::Node]) -> Option<[f64; 4]> {
    use tinker_pdf_svg::path::Segment as Step;
    use tinker_pdf_svg::Node;
    let mut out: Option<[f64; 4]> = None;
    for node in nodes {
        let reached = match node {
            Node::Path {
                outline, stroke, ..
            } => {
                let mut points: Option<[f64; 4]> = None;
                for segment in &outline.segments {
                    let mut add = |p: &[f64; 2]| {
                        points = union(points, Some([p[0], p[1], p[0], p[1]]));
                    };
                    match segment {
                        Step::Move(p) | Step::Line(p) => add(p),
                        Step::Cubic(a, b, c) => {
                            add(a);
                            add(b);
                            add(c);
                        }
                        _ => {}
                    }
                }
                points.map(|[x0, y0, x1, y1]| {
                    // A stroke reaches half its width past the outline, and a
                    // miter join `miter_limit` times that, in its own space.
                    let reach = stroke.as_ref().map_or(0.0, |stroke| {
                        let [a, b, c, d, ..] = stroke.matrix;
                        let scale = (a * a + b * b + c * c + d * d).sqrt();
                        stroke.width.abs() / 2.0 * stroke.miter_limit.max(1.0) * scale
                    });
                    [x0 - reach, y0 - reach, x1 + reach, y1 + reach]
                })
            }
            Node::Image { rect, matrix, .. } => {
                let [x, y, w, h] = *rect;
                Some(mapped(*matrix, [x, y, x + w, y + h]))
            }
            Node::Group { nodes, .. } => scene_bounds(nodes),
            _ => None,
        };
        out = union(out, reached.filter(|r| r.iter().all(|v| v.is_finite())));
    }
    out
}

/// Whether a scene needs transparency to be drawn as it is: a translucent
/// fill or stroke, a translucent or masked group, or an image, whose alpha is
/// the decoder's to find.
#[cfg(feature = "svg")]
fn scene_transparent(nodes: &[tinker_pdf_svg::Node]) -> bool {
    use tinker_pdf_svg::Node;
    nodes.iter().any(|node| match node {
        Node::Path {
            fill_opacity,
            stroke,
            ..
        } => *fill_opacity < 1.0 || stroke.as_ref().is_some_and(|s| s.opacity < 1.0),
        Node::Group {
            nodes,
            opacity,
            mask,
            ..
        } => *opacity < 1.0 || mask.is_some() || scene_transparent(nodes),
        Node::Image { .. } => true,
        _ => false,
    })
}

/// A graphic type as one byte, for the face's map of its images.
fn graphic_key(graphic: Graphic) -> u8 {
    match graphic {
        Graphic::Png => 0,
        Graphic::Jpeg => 1,
        Graphic::Tiff => 2,
    }
}

/// The face's map's byte for a `CBDT` glyph's uncompressed pixels.
const BGRA_KEY: u8 = 3;

/// A `CBDT` picture that is one image, as a bitmap of `width` × `height`
/// pixels; `None` for a composite, whose components are each one.
fn cbdt_bitmap_of<'a>(image: &CbdtImage<'a>, width: u8, height: u8) -> Option<Bitmap<'a>> {
    match image {
        CbdtImage::Png(data) => Some(Bitmap::Graphic(Graphic::Png, data)),
        CbdtImage::Bgra(pixels) => Some(Bitmap::Bgra {
            width,
            height,
            pixels,
        }),
        CbdtImage::Composite(_) => None,
    }
}

/// Premultiplied BGRA pixels as the straight RGB an image under an `/SMask`
/// is drawn with, and that mask's alpha where any pixel is not opaque.
///
/// *Uncompressed color bitmaps* premultiplies the colour — "full-green with
/// half translucency" is `\x00\x80\x00\x80` — and 11.6.5.3 composites an
/// image's own colour through its soft mask, so each channel is divided by
/// its alpha, rounded to the nearest level and held to 255 where a malformed
/// pixel's colour passes its alpha; a pixel of no alpha has no colour, and
/// is black.
fn straight_colour(pixels: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut colour = Vec::with_capacity(pixels.len() / 4 * 3);
    let mut alpha = Vec::with_capacity(pixels.len() / 4);
    for pixel in pixels.chunks_exact(4) {
        let [blue, green, red, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        let straight = |c: u8| -> u8 {
            if a == 0 {
                return 0;
            }
            let value = (u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a);
            u8::try_from(value).unwrap_or(u8::MAX)
        };
        colour.extend_from_slice(&[straight(red), straight(green), straight(blue)]);
        alpha.push(a);
    }
    let opaque = alpha.iter().all(|a| *a == u8::MAX);
    (colour, (!opaque).then_some(alpha))
}

/// Whether a rectangle encloses an area.
fn is_area(rect: &[f64; 4]) -> bool {
    rect.iter().all(|v| v.is_finite()) && rect[2] > rect[0] && rect[3] > rect[1]
}

/// The box of a rectangle's four corners through a matrix.
fn mapped(matrix: [f64; 6], rect: [f64; 4]) -> [f64; 4] {
    let corners = [
        [rect[0], rect[1]],
        [rect[2], rect[1]],
        [rect[2], rect[3]],
        [rect[0], rect[3]],
    ]
    .map(|corner| affine::apply(matrix, corner));
    let mut out = [corners[0][0], corners[0][1], corners[0][0], corners[0][1]];
    for [x, y] in corners {
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

/// Whether `builder` writes under a profile that admits no transparency:
/// ISO 19005-1's, part 1.
pub(crate) fn forbids_transparency(builder: &DocumentBuilder) -> bool {
    builder
        .profile()
        .is_some_and(|profile| profile.part == ArchivalPart::One)
}

/// A glyph's outline, from `glyf` or, in a face without one, from `CFF `.
fn outline_of(sfnt: &Sfnt<'_>, glyph: u16) -> Option<Outline> {
    if sfnt.table(GLYF).is_some() {
        return glyf::outline(sfnt, glyph);
    }
    Cff::parse(sfnt.table(CFF)?)?.outline(glyph)
}

/// An outline's box, as `[x0 y0 x1 y1]`, where it has an area.
fn box_of(outline: &Outline) -> Option<[f64; 4]> {
    let (x0, y0, x1, y1) = outline.bounds()?;
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

/// The union of two boxes, either of which may be absent.
fn union(left: Option<[f64; 4]>, right: Option<[f64; 4]>) -> Option<[f64; 4]> {
    match (left, right) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (one, None) | (None, one) => one,
    }
}

/// One number, rounded to a ten-thousandth, as the builder writes a content
/// stream's: no exponent, and no `-0`.
fn number(out: &mut Vec<u8>, value: f64) {
    let rounded = (value * 1.0e4).round() / 1.0e4;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    out.extend_from_slice(format!("{rounded}").as_bytes());
}

/// Numbers and an operator, space-separated.
fn operator(out: &mut Vec<u8>, values: &[f64], op: &[u8]) {
    for value in values {
        number(out, *value);
        out.push(b' ');
    }
    out.extend_from_slice(op);
    out.push(b'\n');
}

/// A non-stroking colour, from eight-bit components, as `rg`.
fn rgb(out: &mut Vec<u8>, components: [u8; 3]) {
    operator(out, &components.map(|c| f64::from(c) / 255.0), b"rg");
}

/// An outline as path construction operators in font units (8.5.2): a
/// TrueType quadratic raised to the cubic `c` draws, its controls two thirds
/// of the way from each end to the quadratic's.
fn path(out: &mut Vec<u8>, outline: &Outline) {
    let mut at = (0.0f64, 0.0f64);
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                operator(out, &[x, y], b"m");
                at = (x, y);
            }
            Segment::LineTo { x, y } => {
                operator(out, &[x, y], b"l");
                at = (x, y);
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let c1 = (
                    at.0 + 2.0 / 3.0 * (cx - at.0),
                    at.1 + 2.0 / 3.0 * (cy - at.1),
                );
                let c2 = (x + 2.0 / 3.0 * (cx - x), y + 2.0 / 3.0 * (cy - y));
                operator(out, &[c1.0, c1.1, c2.0, c2.1, x, y], b"c");
                at = (x, y);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                operator(out, &[c1x, c1y, c2x, c2y, x, y], b"c");
                at = (x, y);
            }
            Segment::Close => out.extend_from_slice(b"h\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A centred transform is the transform carried to the centre: the centre
    /// stays where it is, and a point a unit right of it lands where the
    /// transform puts a unit vector.
    #[test]
    fn an_around_centre_transform_fixes_its_centre() {
        let paint = Paint::Rotate {
            angle: 8192,
            centre: Some([500, 500]),
            paint: PaintId(1),
            var_index_base: None,
        };
        let matrix = transform_of(&paint, None).expect("a number");
        let centre = affine::apply(matrix, [500.0, 500.0]);
        assert!((centre[0] - 500.0).abs() < 1e-9 && (centre[1] - 500.0).abs() < 1e-9);
        // A quarter turn counter-clockwise takes (+1, 0) from the centre to
        // (0, +1).
        let right = affine::apply(matrix, [501.0, 500.0]);
        assert!((right[0] - 500.0).abs() < 1e-9 && (right[1] - 501.0).abs() < 1e-9);
    }

    /// The skew of *Formats 28 to 31*: `[1, tan ψ, −tan φ, 1, 0, 0]`.
    #[test]
    fn a_skew_is_the_formula_with_its_signs() {
        let paint = Paint::Skew {
            x_angle: 4096,
            y_angle: 0,
            centre: None,
            paint: PaintId(1),
            var_index_base: None,
        };
        let matrix = transform_of(&paint, None).expect("a number");
        assert!((matrix[2] + 1.0).abs() < 1e-12, "{matrix:?}");
        assert_eq!([matrix[0], matrix[1], matrix[3]], [1.0, 0.0, 1.0]);
        // A right angle has no tangent a matrix can hold.
        let right = Paint::Skew {
            x_angle: 8192,
            y_angle: 0,
            centre: None,
            paint: PaintId(1),
            var_index_base: None,
        };
        let matrix = transform_of(&right, None);
        assert!(
            matrix.is_none() || matrix.is_some_and(|m| m[2].abs() > 1e12),
            "{matrix:?}"
        );
    }

    /// `Affine2x3` goes to `cm` in its own order, its `Fixed`s divided by
    /// 65 536.
    #[test]
    fn an_affine_is_written_in_its_own_order() {
        let paint = Paint::Transform {
            matrix: [65536, 32768, -65536, 131072, 655360, -327680],
            paint: PaintId(1),
            var_index_base: None,
        };
        assert_eq!(
            transform_of(&paint, None),
            Some([1.0, 0.5, -1.0, 2.0, 10.0, -5.0])
        );
        let at = affine::apply(transform_of(&paint, None).expect("a number"), [1.0, 1.0]);
        // x' = xx x + xy y + dx, y' = yx x + yy y + dy.
        assert_eq!(at, [1.0 - 1.0 + 10.0, 0.5 + 2.0 - 5.0]);
    }
}
