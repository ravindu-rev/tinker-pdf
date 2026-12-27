//! Vector graphics as data: a page's fills, strokes and clips handed out as
//! [`PathItem`]s by [`crate::Page::vector_data`] and
//! [`crate::DisplayList::vector_data`] (`docs/design/vector-data.md`,
//! ROADMAP row FT-26).
//!
//! # Every field is a recorded one
//!
//! The items are made by a device fed by replaying the display list's
//! recorded calls ([`tinker_pdf_content::replay`]), so an item is a copy,
//! field by field, of the event or events it was made from: its segments as
//! recorded — in default user space, `y` up, `/Rotate` not applied, already
//! carried through the CTM, the space [`crate::Page::text`]'s quads are in —
//! and each paint and line parameter read under its own name from the
//! [`GraphicsState`] the event carries. Nothing is converted, flattened,
//! outlined or intersected: a colour is reported as light and as ink, as the
//! state holds it, and a width or a dash in the user space of the paint, with
//! the CTM at the paint beside it ([`PathItem::ctm`],
//! [`PathItem::page_width`]).
//!
//! The device answers the interpreter's three questions as the list's
//! recorder answered them, by `tinker_pdf_render::Admission`, the renderer's
//! own answers, so it is handed exactly the recorded calls; and a list that is
//! not retained ([`crate::DisplayList::is_retained`]) is interpreted directly
//! into it with the same answers, as [`crate::DisplayList::to_svg`] interprets
//! one, so the two give the same items. Because the answers accept
//! transparency groups, the interpreter resets the alphas and the blend mode
//! inside one (11.6.6): an item reports its **own**, the ones in force for it
//! inside its group, and the group's scope the ones at its `Do`. The two are
//! never multiplied into one.
//!
//! # One item a paint
//!
//! A fill followed at once by a stroke whose segments are the same, number
//! for number, is one [`ItemKind::FillStroke`] item with both paints: what
//! `B`, `B*`, `b` and `b*` paint (8.5.3.1), and a fill and a stroke of one
//! path written in a row draw the same picture. Every other fill and stroke
//! is an item of its own, and every clip is an [`ItemKind::Clip`] item with
//! its segments and its rule and no paint: each `W` or `W*` (8.5.4), and each
//! form's and soft mask's `/BBox`, which arrives as a clip path (8.10.2).
//!
//! # What encloses an item
//!
//! The clips in force are kept as a render keeps its clip stack: each clip
//! appends its item, `q` saves the list's length and `Q` cuts it back, and a
//! form's, an accepted group's and an accepted soft mask's brackets save and
//! restore it as the interpreter restores the state round them. The soft mask
//! in force — the [`VectorScope::SoftMask`] a `gs` installed, which no
//! `/SMask /None` and no `Q` has since removed — is kept on the same stack,
//! and is none inside a transparency group, whose result the mask at its `Do`
//! shapes (11.6.6). An annotation's appearance starts in neither, whatever the
//! page's content leaves in force. The scopes the page opens — forms entered, groups and
//! soft masks accepted, marked-content sequences, Type 3 glyph procedures run
//! in their fonts' resources, and annotations — are a table on the page
//! ([`VectorPage::scopes`]), in the order opened, and each item names the
//! ones open when it was painted, outermost first. A fill or stroke painted
//! inside a text object is a Type 3 glyph's procedure's, since a page's own
//! content paints no path there (8.2): it is kept and flagged
//! [`PathItem::glyph`]. A text object's clip (render modes 4 to 7, 9.3.6) is
//! the glyphs' outlines, which are text and no item, so an item under one does
//! not list it.
//!
//! # The cap
//!
//! A page the display list does not retain is interpreted with no recording
//! budget, so what one page's items hold is capped as SVG's markup is:
//! [`VectorOptions::max_bytes`], [`MAX_VECTOR_BYTES`] by default and never
//! more. An item costs a fixed 256 bytes, 56 for each segment, eight for each
//! dash and for each clip and scope it names, and the bytes of the names its
//! paints carry; a scope a fixed 64 and the bytes of its names — the same on
//! every target, so a page is cut at the same item everywhere. A page whose
//! items pass the cap keeps the items up to the last that fits, in the order
//! painted, and says so ([`VectorWarning::Truncated`]).
//!
//! # Drawings
//!
//! The items a reader sees as one figure are clustered into a [`Drawing`]
//! ([`VectorPage::drawings`]), over the items kept. Every item takes part
//! but a clip, a Type 3 glyph's, one in a hidden layer — under a
//! [`VectorScope::Marked`] that is not visible — and one nothing of which
//! shows ([`PathItem::visible`] `None`). Each one's `visible` box is padded
//! by [`DRAWING_PADDING`] on every side, and two join where their padded
//! boxes meet, edges included, so boxes up to twice the padding apart are one
//! figure. A **page frame** — an item whose padded box holds the crop box's
//! centre and covers at least [`FRAME_SHARE`] of the crop box's width and of
//! its height, a border or a background — joins nothing and is a drawing of
//! its own, so a frame round the page does not make the page one figure.
//!
//! The answer is a union-find over item indices, each union keeping the
//! lower index as the root, so no hashing and no order of pairing decides
//! it: a drawing's items are in item order, its box is the union of their
//! `visible` boxes, and drawings are listed by their first item. What meets
//! is found by a sweep over the padded boxes sorted by their left edge, ties
//! by index, that holds the boxes it has come to in a segment tree on their
//! vertical extent. A box is not joined with every box it meets, which on a
//! page whose items all lie on one another would be every pair of them: the
//! boxes one node of the tree holds lie on one another, so the one that goes
//! on farthest speaks for them, and a node knows when everything held under
//! it is one figure already. The sweep's work is `O(n log n)` whatever meets,
//! and what it holds is a few numbers a box. Every comparison is of the boxes'
//! own numbers, as ranks in their sorted order, and every number is a recorded
//! one, a minimum, a maximum, or one sum with the padding, so the drawings are
//! the same on every target.

use std::sync::Arc;

pub use tinker_pdf_content::{ColorFamily, GroupSpace, LineCap, LineJoin, PathSegment};
use tinker_pdf_content::{Device, Event, GraphicsState, Group, MarkedProps, MaskGroup};
use tinker_pdf_render::Admission;

use crate::annots::AppearanceDevice;
use crate::resources::PageResources;
use crate::{BlendMode, MaskKind};

/// The most one page's items may hold, in bytes as the module documentation
/// counts them: [`VectorOptions::max_bytes`]'s default and its ceiling.
///
/// A page the display list does not retain is interpreted for its items with
/// no recording budget in front of it, so nothing else bounds what it hands
/// out, and a short content stream asks for as much as it likes: a fill is
/// thirteen bytes of `0 0 1 1 re f` and an item of 536. Past the cap the
/// items painted after the last that fits are not kept, and the page says so
/// ([`VectorWarning::Truncated`]): the cap cuts, it never refuses.
///
/// | | Bytes of items |
/// | --- | --- |
/// | The most any fixture in this repository holds | 53 600 |
/// | A 200-page comic, whose pages draw an image and no path | 0 |
/// | A dense 200-page fixed document, 2 000 elements and 40 000 path segments a page | 2 752 000 |
/// | A 300-page reflowable book, a page's rules and borders | 26 800 |
/// | **This cap** | **64 MiB** |
///
/// The display list's own budget (`tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`),
/// which a page's items are a part of when the list retains it.
///
/// A program that has less room than a page may take by default:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{VectorOptions, MAX_VECTOR_BYTES};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// assert_eq!(VectorOptions::default().max_bytes, MAX_VECTOR_BYTES);
/// let max_bytes = MAX_VECTOR_BYTES / 64;
/// let read = page.vector_data(&VectorOptions { max_bytes, ..VectorOptions::default() });
/// assert!(read.warnings.is_empty(), "it had room for them all");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_VECTOR_BYTES: usize = 64 << 20;

/// What an item costs beside its segments, dashes and lists.
const ITEM_BYTES: usize = 256;

/// What a segment costs: its size in memory on every target this engine
/// builds for.
const SEGMENT_BYTES: usize = 56;

/// What a dash, a clip an item names and a scope it names each cost.
const WORD_BYTES: usize = 8;

/// What a scope costs beside its names.
const SCOPE_BYTES: usize = 64;

/// How [`crate::Page::vector_data`] and [`crate::DisplayList::vector_data`]
/// read a page.
///
/// What is drawn on a page, and what somebody has drawn over it since:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::VectorOptions;
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/annotations.pdf");
/// # let page = Document::open(std::fs::read(path)?)?.page(0).ok_or("no page")?;
/// let own = VectorOptions::default();
/// let with_marks = VectorOptions { annotations: true, ..own };
/// assert!(page.vector_data(&own).items.len() < page.vector_data(&with_marks).items.len());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VectorOptions {
    /// Whether the page's annotations are read, after its content, as a render
    /// with the default [`crate::RenderOptions`] draws them (12.5.3), a 3D
    /// annotation always as its normal appearance: each annotation's items under
    /// a [`VectorScope::Annotation`] naming it.
    /// Off by default: an annotation is the annotation model's
    /// ([`crate::Page::annotation_list`]), and its appearance a drawing of
    /// its own.
    pub annotations: bool,
    /// The most the items may hold, in bytes as the module documentation
    /// counts them; a larger value is read as [`MAX_VECTOR_BYTES`].
    pub max_bytes: usize,
}

impl Default for VectorOptions {
    fn default() -> VectorOptions {
        VectorOptions {
            annotations: false,
            max_bytes: MAX_VECTOR_BYTES,
        }
    }
}

/// What an item paints.
///
/// What is drawn on a page and what only bounds it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::ItemKind;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"0 0 90 90 re W n 20 20 99 60 re B 9 9 9 9 re f")
/// # });
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let items = page.vector_data(&VectorOptions::default()).items;
/// let kinds: Vec<ItemKind> = items.iter().map(|item| item.kind).collect();
/// assert_eq!(kinds, [ItemKind::Clip, ItemKind::FillStroke, ItemKind::Fill]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// A fill (8.5.3.3).
    Fill,
    /// A stroke (8.5.3.2).
    Stroke,
    /// A fill and then a stroke of the same path, as `B`, `B*`, `b` and `b*`
    /// paint (8.5.3.1).
    FillStroke,
    /// A path added to the clip (8.5.4), a `W`, a `W*` or a form's or a soft
    /// mask's `/BBox`.
    Clip,
}

/// A fill's or a stroke's paint, as the state at the paint holds it.
///
/// The colours of a chart, as a screen shows them, and which of them were said in inks:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::{ColorFamily, Paint};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"1 0 0 rg 9 9 9 9 re f 0 1 1 0 k 29 9 9 9 re f")
/// # });
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let items = page.vector_data(&VectorOptions::default()).items;
/// let paints: Vec<Paint> = items.into_iter().filter_map(|item| item.fill).collect();
/// assert!(paints.iter().all(|paint| paint.light == [255, 0, 0]));
/// let families: Vec<ColorFamily> = paints.iter().map(|paint| paint.family).collect();
/// assert_eq!(families, [ColorFamily::Rgb, ColorFamily::Cmyk]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// The colour as light, `GraphicsState::fill_color` or `stroke_color`.
    pub light: [u8; 3],
    /// The same at sixteen bits a channel, `fill_wide` or `stroke_wide`.
    pub wide: [u16; 3],
    /// The colour's own DeviceCMYK components, where it was set in DeviceCMYK
    /// (`fill_ink` or `stroke_ink`).
    pub ink: Option<[u8; 4]>,
    /// The device family the colour's values are in.
    pub family: ColorFamily,
    /// The colour space's resource name, where one was set by name.
    pub space: Option<Vec<u8>>,
    /// The pattern's resource name, where one is selected (8.7.3).
    pub pattern: Option<Vec<u8>>,
    /// `ca` for a fill, `CA` for a stroke: the item's own, inside any group.
    pub alpha: f64,
}

/// A stroke's line parameters, in the user space of the paint (8.4.3).
///
/// Which lines of a plan are dashed:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::LineState;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"9 9 m 90 9 l S [4 2] 0 d 9 29 m 90 29 l S"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let items = page.vector_data(&VectorOptions::default()).items;
/// let lines: Vec<LineState> = items.into_iter().filter_map(|item| item.line).collect();
/// let dashed: Vec<bool> = lines.iter().map(|line| !line.dashes.is_empty()).collect();
/// assert_eq!(dashed, [false, true]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct LineState {
    /// `w`.
    pub width: f64,
    /// `J`.
    pub cap: LineCap,
    /// `j`.
    pub join: LineJoin,
    /// `M`.
    pub miter_limit: f64,
    /// `d`'s array; empty for a solid line.
    pub dashes: Vec<f64>,
    /// `d`'s phase.
    pub dash_phase: f64,
}

/// One fill, stroke, fill and stroke, or clip the page records.
///
/// How thick a line is on the page, which a matrix before it made half as thick as it says:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::PathItem;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.5 0 0 0.5 0 0 cm 4 w 20 20 m 180 20 l S"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let line: PathItem = page.vector_data(&VectorOptions::default()).items.remove(0);
/// assert_eq!(
///     (line.line.as_ref().map(|line| line.width), line.page_width()),
///     (Some(4.0), Some(2.0))
/// );
/// // What it covers, with half of that on every side.
/// assert_eq!(line.bbox, Some((9.0, 9.0, 91.0, 11.0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PathItem {
    /// What it paints.
    pub kind: ItemKind,
    /// The path, as recorded: default user space, `y` up, the CTM applied.
    pub segments: Vec<PathSegment>,
    /// The even-odd rule (8.5.3.3), for a fill or a clip; false for a stroke.
    pub even_odd: bool,
    /// A fill's paint.
    pub fill: Option<Paint>,
    /// A stroke's paint.
    pub stroke: Option<Paint>,
    /// A stroke's line parameters.
    pub line: Option<LineState>,
    /// The CTM at the paint, `[a, b, c, d, e, f]`, which carries a width or a
    /// dash from the user space of the paint to the page.
    pub ctm: [f64; 6],
    /// The blend mode in force (11.3.5): the item's own, inside any group.
    pub blend: BlendMode,
    /// Whether a soft mask is in force, as the state says (11.6.5.1).
    pub soft_masked: bool,
    /// The [`VectorScope::SoftMask`] in force, by its index in
    /// [`VectorPage::scopes`], where the mask's group was run.
    pub soft_mask: Option<usize>,
    /// The clip items in force, by their indices in [`VectorPage::items`],
    /// first applied first.
    pub clips: Vec<usize>,
    /// The scopes open, by their indices in [`VectorPage::scopes`],
    /// outermost first.
    pub scopes: Vec<usize>,
    /// Whether a Type 3 glyph's procedure painted it.
    pub glyph: bool,
    /// The box of the segments' points, a stroke's grown on every side by
    /// half its [`PathItem::page_width`]; `None` for a path with no finite
    /// point.
    pub bbox: Option<(f64, f64, f64, f64)>,
    /// [`PathItem::bbox`] cut to each clip's box in force: the item's box on
    /// the page wherever every clip is a rectangle, and an outer bound
    /// otherwise. `None` where nothing of it shows.
    pub visible: Option<(f64, f64, f64, f64)>,
}

impl PathItem {
    /// A stroke's width on the page: `|line_width| · √|det CTM|` — exact
    /// where the CTM scales both axes alike, and the geometric mean of the
    /// two scales where it does not, the reading `observe.rs` makes of a
    /// rule's width. `None` for an item that is no stroke, and where the
    /// product is not finite.
    #[must_use]
    pub fn page_width(&self) -> Option<f64> {
        page_width(self.line.as_ref()?, &self.ctm)
    }
}

/// `line`'s width carried through `ctm`, as [`PathItem::page_width`] says.
pub(crate) fn page_width(line: &LineState, ctm: &[f64; 6]) -> Option<f64> {
    let [a, b, c, d, _, _] = *ctm;
    let width = line.width.abs() * (a * d - b * c).abs().sqrt();
    width.is_finite().then_some(width)
}

/// A scope the page opened, which encloses the items painted inside it.
///
/// Which layer hides a shape that a page has and does not show:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::VectorScope;
///
/// # let mut builder = DocumentBuilder::new();
/// # let notes = builder.add_layer("Notes", false).ok_or("no layers")?;
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"9 9 9 9 re f");
/// #     page.optional(notes, |page| page.raw(b"29 9 9 9 re f"));
/// # });
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let read = page.vector_data(&VectorOptions::default());
/// let hidden_by = |item: usize| {
///     let mut scopes = read.items[item].scopes.iter().map(|&scope| &read.scopes[scope]);
///     scopes.find_map(|scope| match scope {
///         VectorScope::Marked { layer: Some(name), .. } => Some(name.as_str()),
///         _ => None,
///     })
/// };
/// assert_eq!((hidden_by(0), hidden_by(1)), (None, Some("Notes")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum VectorScope {
    /// A form XObject entered (8.10).
    Form {
        /// Its identity, stable within one interpretation.
        id: u64,
        /// The resource name it was invoked by.
        name: Vec<u8>,
    },
    /// A transparency group accepted (11.6.6): its attributes, and the alphas,
    /// blend mode and soft-mask flag at its `Do`, which apply to its result.
    Group {
        /// `/I`.
        isolated: bool,
        /// `/K`.
        knockout: bool,
        /// `/CS`, where it names one.
        space: Option<GroupSpace>,
        /// `ca` at the `Do`.
        fill_alpha: f64,
        /// `CA` at the `Do`.
        stroke_alpha: f64,
        /// `/BM` at the `Do`.
        blend: BlendMode,
        /// Whether a soft mask was in force at the `Do`.
        soft_masked: bool,
    },
    /// A soft mask's group, accepted where a `gs` installed it (11.6.5.2): an
    /// item inside it draws the mask, not the page.
    SoftMask {
        /// `/S`.
        kind: MaskKind,
        /// `/BC` as light, where the mask names one; none is black.
        backdrop: Option<[u8; 3]>,
    },
    /// A marked-content sequence (14.6).
    Marked {
        /// Its tag: `/OC`, `/Artifact`, a structure element's name, or empty
        /// for a damaged `BDC`.
        tag: Vec<u8>,
        /// Its `/MCID` (14.7.4.2).
        mcid: Option<u32>,
        /// The content stream its property list was written in: a form's
        /// packed reference, `num << 16 | gen`, or 0 for the page's own and
        /// for a sequence with no property list.
        stream: u64,
        /// Whether this scope alone paints (8.11.3.2): its own visibility,
        /// not the enclosing one.
        visible: bool,
        /// The layer that hides it, by name, exactly where it is hidden.
        layer: Option<String>,
    },
    /// A Type 3 glyph's procedure run in its font's own `/Resources` (9.6.5,
    /// Table 121).
    Type3 {
        /// The font's identity in the scope that shows the glyph.
        font: u64,
    },
    /// An annotation's appearance, read after the content where
    /// [`VectorOptions::annotations`] asks.
    Annotation {
        /// Its position in the page's `/Annots`, as
        /// [`crate::Page::render_annotation`] counts it.
        index: usize,
    },
}

/// What reading a page's items had to tolerate (ruling 10).
///
/// Remedy: raise `VectorOptions::max_bytes`, or read a part of the page.
///
/// A page that has more shapes than there was room for:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::VectorWarning;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(&b"9 9 9 9 re f\n".repeat(100)));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let read = page.vector_data(&VectorOptions { max_bytes: 4096, ..VectorOptions::default() });
/// let [VectorWarning::Truncated { kept, painted }] = read.warnings[..] else {
///     return Err("all of them fit".into());
/// };
/// assert_eq!((kept, painted), (read.items.len(), 100));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VectorWarning {
    /// The items passed [`VectorOptions::max_bytes`]: those painted after the
    /// last that fits are not kept.
    Truncated {
        /// How many were kept.
        kept: usize,
        /// How many the page painted.
        painted: usize,
    },
}

/// A page's fills, strokes and clips as data.
///
/// The figures of a page, each made of as many shapes as it has:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::VectorPage;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"9 9 9 9 re f 20 9 9 9 re f 150 60 30 30 re f");
/// # });
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let read: VectorPage = page.vector_data(&VectorOptions::default());
/// let shapes: Vec<usize> = read.drawings.iter().map(|figure| figure.items.len()).collect();
/// assert_eq!(shapes, [2, 1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorPage {
    /// The items, in the order painted.
    pub items: Vec<PathItem>,
    /// The scopes the page opened, in the order opened.
    pub scopes: Vec<VectorScope>,
    /// What reading them had to tolerate.
    pub warnings: Vec<VectorWarning>,
    /// The items clustered into the figures a reader sees, listed by their
    /// first item (the module documentation's *Drawings*).
    pub drawings: Vec<Drawing>,
}

/// Items a reader sees as one figure: [`VectorPage::drawings`].
///
/// A figure of a page as a picture by itself:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, PixelRegion, RenderOptions, VectorOptions};
/// use tinker_pdf::Drawing;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"120 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let figure: Drawing = page.vector_data(&VectorOptions::default()).drawings.remove(0);
/// let (left, bottom, right, top) = figure.bbox;
/// let (x, y) = page.user_to_view(left, top, 72.0);
/// let size = ((right - left) as u32, (top - bottom) as u32);
/// let region = Some(PixelRegion::new(x as u32, y as u32, size.0, size.1));
/// let picture = page.render(&RenderOptions { region, ..RenderOptions::default() });
/// assert_eq!((picture.width, picture.is_unicolour()), (60, Some(true)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    /// Its items, by their indices in [`VectorPage::items`], in item order.
    pub items: Vec<usize>,
    /// The union of its items' [`PathItem::visible`] boxes, as `(x0, y0, x1,
    /// y1)` in default user space.
    pub bbox: (f64, f64, f64, f64),
}

/// The padding, in units of default user space, round each item's
/// [`PathItem::visible`] box when items are clustered into drawings: a
/// figure's parts — a dash, an arrowhead off its shaft, a leader and its
/// callout — stand a few units apart, and two figures by at least a margin,
/// a line of text and more, so boxes up to twice this apart join and a figure
/// a line of body text away from its neighbour does not.
///
/// Two shapes are one figure where they are no farther apart than the padding of both:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::DRAWING_PADDING;
///
/// let figures = |gap: f64| {
///     let mut builder = DocumentBuilder::new();
///     builder.add_page(200.0, 100.0, |page| {
///         page.raw(b"20 20 30 30 re f");
///         page.fill_rect(50.0 + gap, 20.0, 30.0, 30.0, 0.0);
///     });
///     let page = Document::open(builder.finish()).ok()?.page(0)?;
///     Some(page.vector_data(&VectorOptions::default()).drawings.len())
/// };
/// assert_eq!(figures(2.0 * DRAWING_PADDING - 1.0), Some(1));
/// assert_eq!(figures(2.0 * DRAWING_PADDING + 1.0), Some(2));
/// ```
pub const DRAWING_PADDING: f64 = 3.0;

/// The share of the crop box's width and of its height an item's padded box
/// covers, holding the crop box's centre, for it to be a page frame — a
/// border or a background — which joins no other item into a drawing.
///
/// The line round a page joins nothing that is within it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VectorOptions};
/// use tinker_pdf::FRAME_SHARE;
///
/// let (width, height) = (200.0, 100.0);
/// let share = FRAME_SHARE + 0.1; // A frame, since it goes round more than this of the page.
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(width, height, |page| {
///     let (w, h) = (width * share, height * share);
///     let (x, y) = ((width - w) / 2.0, (height - h) / 2.0);
///     page.raw(format!("{x} {y} {w} {h} re S 90 40 20 20 re f").as_bytes());
/// });
/// let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// assert_eq!(page.vector_data(&VectorOptions::default()).drawings.len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const FRAME_SHARE: f64 = 0.8;

/// The facade's blend mode for the interpreter's, which names the same
/// sixteen (11.3.5).
pub(crate) fn blend(mode: tinker_pdf_content::BlendMode) -> BlendMode {
    use tinker_pdf_content::BlendMode as Content;
    match mode {
        Content::Normal => BlendMode::Normal,
        Content::Multiply => BlendMode::Multiply,
        Content::Screen => BlendMode::Screen,
        Content::Overlay => BlendMode::Overlay,
        Content::Darken => BlendMode::Darken,
        Content::Lighten => BlendMode::Lighten,
        Content::ColorDodge => BlendMode::ColorDodge,
        Content::ColorBurn => BlendMode::ColorBurn,
        Content::HardLight => BlendMode::HardLight,
        Content::SoftLight => BlendMode::SoftLight,
        Content::Difference => BlendMode::Difference,
        Content::Exclusion => BlendMode::Exclusion,
        Content::Hue => BlendMode::Hue,
        Content::Saturation => BlendMode::Saturation,
        Content::Color => BlendMode::Color,
        Content::Luminosity => BlendMode::Luminosity,
    }
}

/// The fill's paint in `state`.
pub(crate) fn fill_paint(state: &GraphicsState) -> Paint {
    let (light, wide) = (state.fill_color, state.fill_wide);
    Paint {
        light: [light.r, light.g, light.b],
        wide: [wide.r, wide.g, wide.b],
        ink: state.fill_ink,
        family: state.fill_family,
        space: state.fill_space.clone(),
        pattern: state.fill_pattern.clone(),
        alpha: state.fill_alpha,
    }
}

/// The stroke's paint in `state`.
pub(crate) fn stroke_paint(state: &GraphicsState) -> Paint {
    let (light, wide) = (state.stroke_color, state.stroke_wide);
    Paint {
        light: [light.r, light.g, light.b],
        wide: [wide.r, wide.g, wide.b],
        ink: state.stroke_ink,
        family: state.stroke_family,
        space: state.stroke_space.clone(),
        pattern: state.stroke_pattern.clone(),
        alpha: state.stroke_alpha,
    }
}

/// The line parameters in `state`.
pub(crate) fn line_state(state: &GraphicsState) -> LineState {
    LineState {
        width: state.line_width,
        cap: state.line_cap,
        join: state.line_join,
        miter_limit: state.miter_limit,
        dashes: state.dashes.clone(),
        dash_phase: state.dash_phase,
    }
}

/// The box of the finite points of `segments`, a curve's control points
/// among them, or `None` where none is finite.
pub(crate) fn points_box(segments: &[PathSegment]) -> Option<(f64, f64, f64, f64)> {
    let mut out: Option<(f64, f64, f64, f64)> = None;
    let mut add = |x: f64, y: f64| {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        out = Some(match out {
            None => (x, y, x, y),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
        });
    };
    for segment in segments {
        match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => add(x, y),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                add(x1, y1);
                add(x2, y2);
                add(x3, y3);
            }
            PathSegment::Close => {}
        }
    }
    out
}

/// What `item` costs against the budget, as the module documentation counts.
fn item_bytes(item: &PathItem) -> usize {
    let names = |paint: &Option<Paint>| {
        paint.as_ref().map_or(0, |p| {
            p.space
                .as_ref()
                .map_or(0, Vec::len)
                .saturating_add(p.pattern.as_ref().map_or(0, Vec::len))
        })
    };
    let words = item
        .line
        .as_ref()
        .map_or(0, |line| line.dashes.len())
        .saturating_add(item.clips.len())
        .saturating_add(item.scopes.len());
    ITEM_BYTES
        .saturating_add(item.segments.len().saturating_mul(SEGMENT_BYTES))
        .saturating_add(words.saturating_mul(WORD_BYTES))
        .saturating_add(names(&item.fill))
        .saturating_add(names(&item.stroke))
}

/// What `scope` costs against the budget, as the module documentation
/// counts.
fn scope_bytes(scope: &VectorScope) -> usize {
    let names = match scope {
        VectorScope::Form { name, .. } => name.len(),
        VectorScope::Marked { tag, layer, .. } => tag
            .len()
            .saturating_add(layer.as_ref().map_or(0, String::len)),
        _ => 0,
    };
    SCOPE_BYTES.saturating_add(names)
}

/// Which kind a scope is, to close the innermost open one of a kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Form,
    Group,
    SoftMask,
    Marked,
    Type3,
    Annotation,
}

impl ScopeKind {
    fn of(scope: &VectorScope) -> ScopeKind {
        match scope {
            VectorScope::Form { .. } => ScopeKind::Form,
            VectorScope::Group { .. } => ScopeKind::Group,
            VectorScope::SoftMask { .. } => ScopeKind::SoftMask,
            VectorScope::Marked { .. } => ScopeKind::Marked,
            VectorScope::Type3 { .. } => ScopeKind::Type3,
            VectorScope::Annotation { .. } => ScopeKind::Annotation,
        }
    }
}

/// The device that makes a page's items from the calls it is handed: a
/// display list's replayed, or a page's interpreted. See the module
/// documentation.
pub(crate) struct VectorDevice {
    items: Vec<PathItem>,
    scopes: Vec<VectorScope>,
    /// The scopes open, outermost first, each by its index in `scopes` with
    /// its kind; a scope opened after the budget was passed is open by its
    /// kind alone, with no index.
    open: Vec<(ScopeKind, Option<usize>)>,
    /// The clip items in force, first applied first.
    clips: Vec<usize>,
    /// The soft mask in force.
    mask: Option<usize>,
    /// What each open `q`, and each open bracket the interpreter restores the
    /// state round, saved: the clips' length and the soft mask in force.
    saved: Vec<(usize, Option<usize>)>,
    /// A fill held back until the next call says whether a stroke of the same
    /// path follows it at once.
    pending: Option<PathItem>,
    /// How many text objects are open: a path painted inside one is a Type 3
    /// glyph's procedure's.
    text: u32,
    /// The renderer's answers, as the list's recorder gave them.
    admission: Admission,
    /// What the kept items and scopes hold, against `budget`.
    bytes: usize,
    budget: usize,
    /// How many items the page painted, kept or not.
    painted: usize,
    /// Whether the budget was passed, after which nothing more is kept.
    full: bool,
}

impl VectorDevice {
    /// A device with nothing painted, keeping what `options` allows.
    pub(crate) fn new(options: &VectorOptions) -> VectorDevice {
        VectorDevice {
            items: Vec::new(),
            scopes: Vec::new(),
            open: Vec::new(),
            clips: Vec::new(),
            mask: None,
            saved: Vec::new(),
            pending: None,
            text: 0,
            admission: Admission::new(),
            bytes: 0,
            budget: options.max_bytes.min(MAX_VECTOR_BYTES),
            painted: 0,
            full: false,
        }
    }

    /// The page read: every item kept, the scopes, whether the budget cut
    /// the items, and the items kept clustered into drawings on a page whose
    /// crop box is `crop`, `(x0, y0, x1, y1)` in default user space.
    pub(crate) fn finish(mut self, crop: (f64, f64, f64, f64)) -> VectorPage {
        self.flush();
        let mut warnings = Vec::new();
        if self.full {
            warnings.push(VectorWarning::Truncated {
                kept: self.items.len(),
                painted: self.painted,
            });
        }
        let mut page = VectorPage {
            items: self.items,
            scopes: self.scopes,
            warnings,
            drawings: Vec::new(),
        };
        page.drawings = drawings(&page, crop);
        page
    }

    /// Whether `cost` more bytes fit, spending them if they do; once one does
    /// not, nothing more is kept.
    fn spend(&mut self, cost: usize) -> bool {
        if self.full {
            return false;
        }
        match self
            .bytes
            .checked_add(cost)
            .filter(|total| *total <= self.budget)
        {
            Some(total) => {
                self.bytes = total;
                true
            }
            None => {
                self.full = true;
                false
            }
        }
    }

    /// Keeps `item` where it fits, and says at which index.
    fn keep(&mut self, item: PathItem) -> Option<usize> {
        self.painted = self.painted.saturating_add(1);
        if !self.spend(item_bytes(&item)) {
            return None;
        }
        self.items.push(item);
        Some(self.items.len() - 1)
    }

    /// Ends the fill held back, as an item of its own: whatever call comes
    /// next, it is no stroke of the same path at once.
    fn flush(&mut self) {
        if let Some(item) = self.pending.take() {
            self.keep(item);
        }
    }

    /// An item of `kind` painting `path` under `state`, in what encloses it
    /// now, with no paint yet.
    fn item(
        &self,
        kind: ItemKind,
        path: &[PathSegment],
        state: &GraphicsState,
        even_odd: bool,
    ) -> PathItem {
        let m = state.ctm;
        PathItem {
            kind,
            segments: path.to_vec(),
            even_odd,
            fill: None,
            stroke: None,
            line: None,
            ctm: [m.a, m.b, m.c, m.d, m.e, m.f],
            blend: blend(state.blend),
            soft_masked: state.soft_masked,
            soft_mask: self.mask,
            clips: self.clips.clone(),
            scopes: self.open.iter().filter_map(|(_, at)| *at).collect(),
            glyph: self.text > 0,
            bbox: None,
            visible: None,
        }
    }

    /// Sets `item`'s box and what of it shows, once its paint is known.
    fn place(&self, mut item: PathItem) -> PathItem {
        let grow = item
            .line
            .as_ref()
            .and_then(|line| page_width(line, &item.ctm))
            .map_or(0.0, |width| width / 2.0);
        item.bbox = points_box(&item.segments)
            .map(|(x0, y0, x1, y1)| (x0 - grow, y0 - grow, x1 + grow, y1 + grow));
        let mut visible = item.bbox;
        for clip in &item.clips {
            let clip = self.items.get(*clip).and_then(|c| c.bbox);
            visible = match (visible, clip) {
                (Some((a0, b0, a1, b1)), Some((c0, d0, c1, d1))) => {
                    let cut = (a0.max(c0), b0.max(d0), a1.min(c1), b1.min(d1));
                    (cut.0 <= cut.2 && cut.1 <= cut.3).then_some(cut)
                }
                // A clip with no point clips everything away.
                _ => None,
            };
        }
        item.visible = visible;
        item
    }

    /// Opens `scope`, keeping it where it fits.
    fn open_scope(&mut self, scope: VectorScope) -> Option<usize> {
        let kind = ScopeKind::of(&scope);
        let at = self.spend(scope_bytes(&scope)).then(|| {
            self.scopes.push(scope);
            self.scopes.len() - 1
        });
        self.open.push((kind, at));
        at
    }

    /// Closes the innermost open scope of `kind`, and says which it was.
    fn close_scope(&mut self, kind: ScopeKind) -> Option<usize> {
        let position = self.open.iter().rposition(|(k, _)| *k == kind)?;
        self.open.remove(position).1
    }

    /// Saves the clips' length and the soft mask, as a `q` does.
    fn save(&mut self) {
        self.saved.push((self.clips.len(), self.mask));
    }

    /// Restores what the last [`VectorDevice::save`] saved, as a `Q` does.
    fn restore(&mut self) {
        if let Some((clips, mask)) = self.saved.pop() {
            self.clips.truncate(clips);
            self.mask = mask;
        }
    }
}

impl Device for VectorDevice {
    fn show_glyph(&mut self, _glyph: &tinker_pdf_content::Glyph, _state: &GraphicsState) {
        self.flush();
    }

    fn begin_text(&mut self) {
        self.flush();
        self.text = self.text.saturating_add(1);
    }

    fn end_text(&mut self) {
        self.flush();
        self.text = self.text.saturating_sub(1);
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.flush();
        let mut item = self.item(ItemKind::Fill, path, state, even_odd);
        item.fill = Some(fill_paint(state));
        self.pending = Some(self.place(item));
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        // 8.5.3.1: `B` fills the path and then strokes it, and a fill and a
        // stroke of one path in a row draw the same picture: one item.
        let item = match self.pending.take() {
            Some(mut fill) if fill.segments == path => {
                fill.kind = ItemKind::FillStroke;
                fill.stroke = Some(stroke_paint(state));
                fill.line = Some(line_state(state));
                fill
            }
            pending => {
                self.pending = pending;
                self.flush();
                let mut item = self.item(ItemKind::Stroke, path, state, false);
                item.stroke = Some(stroke_paint(state));
                item.line = Some(line_state(state));
                item
            }
        };
        let item = self.place(item);
        self.keep(item);
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.flush();
        let item = self.item(ItemKind::Clip, path, state, even_odd);
        let item = self.place(item);
        if let Some(at) = self.keep(item) {
            self.clips.push(at);
        }
    }

    fn save_state(&mut self) {
        self.flush();
        self.save();
    }

    fn restore_state(&mut self) {
        self.flush();
        self.restore();
    }

    fn draw_image(&mut self, _image: &tinker_pdf_content::ImageRef, _state: &GraphicsState) {
        self.flush();
    }

    fn draw_shading(&mut self, _name: &[u8], _state: &GraphicsState) {
        self.flush();
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        self.flush();
        self.admission.begin_marked_content(visible);
        self.open_scope(VectorScope::Marked {
            tag: tag.to_vec(),
            mcid: props.and_then(|p| p.mcid),
            stream: props.map_or(0, |p| p.stream),
            visible,
            layer: hidden_layer.map(str::to_owned),
        });
    }

    fn end_marked_content(&mut self) {
        self.flush();
        self.admission.end_marked_content();
        self.close_scope(ScopeKind::Marked);
    }

    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        self.flush();
        // The renderer enters every form; the interpreter restores the state
        // where the form ends, its clip among it.
        self.save();
        self.open_scope(VectorScope::Form {
            id,
            name: name.to_vec(),
        });
        true
    }

    fn end_form(&mut self, _id: u64) {
        self.flush();
        self.close_scope(ScopeKind::Form);
        self.restore();
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        self.flush();
        self.open_scope(VectorScope::Type3 { font });
    }

    fn end_type3_glyph(&mut self) {
        self.flush();
        self.close_scope(ScopeKind::Type3);
    }

    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        self.flush();
        if !self.admission.begin_group() {
            return false;
        }
        // 11.6.6: the mask at the `Do` shapes the group's result, and none is
        // in force inside it.
        self.save();
        self.mask = None;
        self.open_scope(VectorScope::Group {
            isolated: group.isolated,
            knockout: group.knockout,
            space: group.space,
            fill_alpha: state.fill_alpha,
            stroke_alpha: state.stroke_alpha,
            blend: blend(state.blend),
            soft_masked: state.soft_masked,
        });
        true
    }

    fn end_group(&mut self) {
        self.flush();
        self.admission.end_group();
        self.close_scope(ScopeKind::Group);
        self.restore();
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        self.flush();
        if !self.admission.begin_soft_mask() {
            return false;
        }
        self.save();
        self.mask = None;
        self.open_scope(VectorScope::SoftMask {
            kind: if mask.luminosity {
                MaskKind::Luminosity
            } else {
                MaskKind::Alpha
            },
            backdrop: mask.backdrop.map(|c| [c.r, c.g, c.b]),
        });
        true
    }

    fn end_soft_mask(&mut self) {
        self.flush();
        self.admission.end_soft_mask();
        let scope = self.close_scope(ScopeKind::SoftMask);
        self.restore();
        // 11.6.5.1: the mask the group drew is in force from here.
        self.mask = scope;
    }

    fn clear_soft_mask(&mut self) {
        self.flush();
        self.mask = None;
    }

    fn group_budget_spent(&mut self) {
        self.flush();
        self.admission.note_budget_spent();
    }

    fn recursion_refused(&mut self) {
        self.flush();
    }

    fn nested_budget_spent(&mut self) {
        self.flush();
    }

    fn depth_refused(&mut self) {
        self.flush();
    }

    fn answers_alike(&self, events: &[Event]) -> bool {
        self.admission.answers_alike(events)
    }
}

// ---- Drawings (FT-26.3) ------------------------------------------------------

/// A box as `(x0, y0, x1, y1)`.
type Extent = (f64, f64, f64, f64);

/// An item's index and its padded box, as the sweep takes them.
type Padded = (usize, Extent);

/// `page`'s items clustered into drawings on a page whose crop box is `crop`,
/// as the module documentation's *Drawings* says.
pub(crate) fn drawings(page: &VectorPage, crop: Extent) -> Vec<Drawing> {
    let count = page.items.len();
    let (cx0, cx1) = (crop.0.min(crop.2), crop.0.max(crop.2));
    let (cy0, cy1) = (crop.1.min(crop.3), crop.1.max(crop.3));
    let centre = ((cx0 + cx1) / 2.0, (cy0 + cy1) / 2.0);
    // The share of `lo..hi` that a box from `from` to `to` covers.
    let covers =
        |from: f64, to: f64, lo: f64, hi: f64| to.min(hi) - from.max(lo) >= FRAME_SHARE * (hi - lo);

    // Each item that takes part, its padded box — `+ 0.0` reading a negative
    // zero as zero, so that a box ending at `-0` meets one starting at `0` —
    // and whether it is a page frame.
    let mut parts: Vec<Padded> = Vec::new();
    let mut frame = vec![false; count];
    let mut taking = vec![false; count];
    for (index, item) in page.items.iter().enumerate() {
        let Some((x0, y0, x1, y1)) = item.visible else {
            continue;
        };
        let hidden = item.scopes.iter().any(|at| {
            matches!(
                page.scopes.get(*at),
                Some(VectorScope::Marked { visible: false, .. })
            )
        });
        if item.kind == ItemKind::Clip || item.glyph || hidden {
            continue;
        }
        taking[index] = true;
        let padded = (
            x0 - DRAWING_PADDING + 0.0,
            y0 - DRAWING_PADDING + 0.0,
            x1 + DRAWING_PADDING + 0.0,
            y1 + DRAWING_PADDING + 0.0,
        );
        let holds_centre = padded.0 <= centre.0
            && centre.0 <= padded.2
            && padded.1 <= centre.1
            && centre.1 <= padded.3;
        if holds_centre
            && covers(padded.0, padded.2, cx0, cx1)
            && covers(padded.1, padded.3, cy0, cy1)
        {
            frame[index] = true;
        } else {
            parts.push((index, padded));
        }
    }

    let mut parent: Vec<usize> = (0..count).collect();
    join_what_meets(&parts, &mut parent);

    let mut drawing_of: Vec<Option<usize>> = vec![None; count];
    let mut out: Vec<Drawing> = Vec::new();
    for index in (0..count).filter(|index| taking[*index]) {
        let Some(visible) = page.items[index].visible else {
            continue;
        };
        // A page frame joins nothing, so it is its own root.
        let root = if frame[index] {
            index
        } else {
            root_of(&mut parent, index)
        };
        match drawing_of[root] {
            Some(at) => {
                let drawing = &mut out[at];
                drawing.items.push(index);
                let (x0, y0, x1, y1) = drawing.bbox;
                drawing.bbox = (
                    x0.min(visible.0),
                    y0.min(visible.1),
                    x1.max(visible.2),
                    y1.max(visible.3),
                );
            }
            None => {
                drawing_of[root] = Some(out.len());
                out.push(Drawing {
                    items: vec![index],
                    bbox: visible,
                });
            }
        }
    }
    out
}

/// The root of `index`'s set, the lowest index in it, each step of the way
/// pointed at the root.
fn root_of(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    let mut at = index;
    while parent[at] != root {
        let next = parent[at];
        parent[at] = root;
        at = next;
    }
    root
}

/// Joins `a`'s set and `b`'s, keeping the lower root.
fn join(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (root_of(parent, a), root_of(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb);
    }
}

/// Joins in `parent` the sets of every two of `boxes`, each an item's index
/// and its padded box, that meet, edges included: the sweep the module
/// documentation's *Drawings* describes.
fn join_what_meets(boxes: &[Padded], parent: &mut [usize]) {
    // Every edge as its rank among the edges of its axis: comparisons of
    // ranks are comparisons of the numbers, and the ranks are what the tree
    // is over.
    let ranks = |edges: &mut Vec<f64>| {
        edges.sort_by(f64::total_cmp);
        edges.dedup();
    };
    let mut xs: Vec<f64> = boxes.iter().flat_map(|(_, b)| [b.0, b.2]).collect();
    let mut ys: Vec<f64> = boxes.iter().flat_map(|(_, b)| [b.1, b.3]).collect();
    ranks(&mut xs);
    ranks(&mut ys);
    let rank = |edges: &[f64], value: f64| {
        edges
            .binary_search_by(|edge| edge.total_cmp(&value))
            .unwrap_or_else(|at| at)
    };
    let mut arrivals: Vec<Arrival> = boxes
        .iter()
        .map(|(item, b)| Arrival {
            left: rank(&xs, b.0),
            item: *item,
            right: rank(&xs, b.2),
            bottom: rank(&ys, b.1),
            top: rank(&ys, b.3),
        })
        .collect();
    crate::sort::by_key(&mut arrivals, |new| (new.left, new.item));

    let mut swept = Swept::new(ys.len());
    for new in &arrivals {
        swept.add(new, parent);
    }
}

/// A box as the sweep comes to it: its item, and its edges as their ranks.
struct Arrival {
    left: usize,
    item: usize,
    right: usize,
    bottom: usize,
    top: usize,
}

/// A box the sweep has come to: how far it goes on, as the rank of its right
/// edge, and its item. The greater of two goes on farther.
type Reach = Option<(usize, usize)>;

/// The boxes the sweep has come to, as a segment tree over the ranks of their
/// horizontal edges (`docs/design/vector-data.md`): a box is held at the nodes
/// whose ranks its extent covers and whose parent's it does not, at most two a
/// level.
///
/// Two boxes that hold one rank, and whose right edges the sweep has not
/// passed, meet, for both are where the sweep stands. So all that a node holds
/// is of one set, as each was joined with what the node held when it came, and
/// the box that goes on farthest speaks for the others: when the sweep passes
/// it, it has passed them all.
struct Swept {
    /// How many ranks there are.
    size: usize,
    /// The nodes, the root first and a node's children at twice and twice and
    /// one more its position.
    nodes: Vec<Node>,
}

/// What [`Swept`] knows of the boxes held at one node and at those under it.
#[derive(Clone, Copy, Default)]
struct Node {
    /// The box that goes on farthest of those held at the node itself.
    here: Reach,
    /// The same of those held here or under it.
    within: Reach,
    /// Whether those of them that the sweep has not passed are known to be of
    /// one set. It stays so until another box comes to be held under the node.
    joined: bool,
}

impl Swept {
    /// A tree over `size` ranks holding nothing.
    fn new(size: usize) -> Swept {
        Swept {
            size,
            nodes: vec![Node::default(); 4 * size.max(1)],
        }
    }

    /// Joins `new` with every box it meets, and holds it.
    fn add(&mut self, new: &Arrival, parent: &mut [usize]) {
        self.place(new, 1, 0, self.size.saturating_sub(1), parent);
    }

    /// Joins `new` with what it meets of the boxes held at `node`, whose ranks
    /// are `from` to `to`, and under it, and holds it at those of these nodes
    /// that it covers.
    fn place(&mut self, new: &Arrival, node: usize, from: usize, to: usize, parent: &mut [usize]) {
        if new.top < from || to < new.bottom || node >= self.nodes.len() {
            return;
        }
        if new.bottom <= from && to <= new.top {
            self.gather(new, node, parent);
            let reach = Some((new.right, new.item));
            let held = &mut self.nodes[node];
            held.here = held.here.max(reach);
            held.within = held.within.max(reach);
            held.joined = true;
            return;
        }
        if let Some(item) = ahead(self.nodes[node].here, new.left) {
            join(parent, new.item, item);
        }
        let middle = from + (to - from) / 2;
        self.place(new, 2 * node, from, middle, parent);
        self.place(new, 2 * node + 1, middle + 1, to, parent);
        self.sum_up(node, new.left, parent);
    }

    /// Joins `new` with every box held at `node` and under it that the sweep
    /// has not passed: a node whose boxes are one set already is asked for one
    /// of them, and any other is one from here on.
    fn gather(&mut self, new: &Arrival, node: usize, parent: &mut [usize]) {
        let Some(held) = self.nodes.get(node).copied() else {
            return;
        };
        let Some(farthest) = ahead(held.within, new.left) else {
            return;
        };
        join(parent, new.item, farthest);
        if held.joined {
            return;
        }
        if let Some(item) = ahead(held.here, new.left) {
            join(parent, new.item, item);
        }
        self.gather(new, 2 * node, parent);
        self.gather(new, 2 * node + 1, parent);
        self.nodes[node].joined = true;
    }

    /// Reads again what `node` knows of the nodes under it, with the sweep at
    /// the rank `left`.
    fn sum_up(&mut self, node: usize, left: usize, parent: &mut [usize]) {
        let under = |at: usize| self.nodes.get(at).copied().unwrap_or_default();
        let (here, low, high) = (self.nodes[node].here, under(2 * node), under(2 * node + 1));
        let mut set = None;
        let mut joined = true;
        for (reach, one) in [
            (here, true),
            (low.within, low.joined),
            (high.within, high.joined),
        ] {
            let Some(item) = ahead(reach, left) else {
                continue;
            };
            let root = root_of(parent, item);
            joined &= one && *set.get_or_insert(root) == root;
        }
        let held = &mut self.nodes[node];
        held.within = here.max(low.within).max(high.within);
        held.joined = joined;
    }
}

/// The item of `reach`, unless its right edge lies before the rank `left`,
/// where the sweep stands.
fn ahead(reach: Reach, left: usize) -> Option<usize> {
    reach
        .filter(|(right, _)| *right >= left)
        .map(|(_, item)| item)
}

/// An appearance is read through the device as the page's content is: the
/// device resolves no name, so a scope changes nothing, and each annotation
/// opens a [`VectorScope::Annotation`] that the next one, or the end, closes. It
/// starts in no clip, no soft mask and no text object, whatever the content before
/// it leaves in force (`Renderer::push_resources`).
impl AppearanceDevice for VectorDevice {
    fn push_scope(&mut self, _scope: Arc<PageResources>) {}

    fn pop_scope(&mut self) {}

    fn annotation(&mut self, index: usize, _widget: bool) {
        self.flush();
        self.clips.clear();
        self.mask = None;
        self.text = 0;
        self.close_scope(ScopeKind::Annotation);
        self.open_scope(VectorScope::Annotation { index });
    }
}

#[cfg(test)]
mod tests {
    use tinker_pdf_content::{Event, GraphicsState};

    use super::*;
    use crate::Document;

    /// A one-page document of `objects`, numbered from 1, with a
    /// cross-reference table: object 1 is the catalog, 2 the page tree and 3
    /// the page.
    fn pdf(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (at, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", at + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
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

    /// A stream object of `dict`'s entries and `content`.
    fn stream(dict: &str, content: &str) -> String {
        format!(
            "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    }

    /// A page showing every field an item carries: each segment kind, a
    /// colour in every device family and in a named space, a pattern, every
    /// line parameter, the alphas and a blend mode from a `gs`, both rules,
    /// a scaled and a turned CTM, a `B`, and a fill and a stroke of two paths
    /// in a row.
    fn fields_page() -> Document {
        let content = "q 2 0 0 2 10 10 cm\n\
             1 0 0 rg 0 0 10 10 re f\n\
             0 0 1 RG 3 w 1 J 1 j 4 M [2 1] 0.5 d 20 0 m 30 0 l S\n\
             0.1 0.2 0.3 0.4 k 0 0 0 1 K 40 0 m 50 10 l 60 0 50 -10 45 -5 c h B\n\
             /G0 gs 0.5 g 0 0 m 10 10 l 0 10 l h f*\n\
             /CS0 cs 1 sc 70 0 m 80 0 l 80 10 v 70 10 y h f\n\
             /Pattern cs /P0 scn 90 0 10 10 re f\n\
             0 1 0 rg 0 20 5 5 re f 0 30 m 5 35 l S\n\
             0 0 100 100 re W* n\n\
             Q\n\
             q 0 1 -1 0 150 0 cm 2 J 2 j 10 M 0.5 w 0 0 m 5 5 l S Q\n\
             q 2 0 0 8 0 0 cm 3 w 0 0 m 1 0 l S Q\n\
             5 5 m 15 15 l B*\n";
        let pattern = stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
             /BBox [0 0 4 4] /XStep 4 /YStep 4 /Resources << >>",
            "0 0 2 2 re f",
        );
        Document::open(pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
             /Resources << /ExtGState << /G0 << /ca 0.5 /CA 0.25 /BM /Multiply >> >> \
             /ColorSpace << /CS0 [/Indexed /DeviceRGB 1 <ff000000ff00>] >> \
             /Pattern << /P0 5 0 R >> >> >>"
                .to_owned(),
            stream("", content),
            pattern,
        ]))
        .expect("it opens")
    }

    /// `paint` is the fill's or the stroke's of `state`, field by field.
    fn assert_paint(paint: Option<&Paint>, state: &GraphicsState, fill: bool, what: &str) {
        let paint = paint.unwrap_or_else(|| panic!("{what}: a paint"));
        let (light, wide, ink, family, space, pattern, alpha) = if fill {
            (
                state.fill_color,
                state.fill_wide,
                state.fill_ink,
                state.fill_family,
                &state.fill_space,
                &state.fill_pattern,
                state.fill_alpha,
            )
        } else {
            (
                state.stroke_color,
                state.stroke_wide,
                state.stroke_ink,
                state.stroke_family,
                &state.stroke_space,
                &state.stroke_pattern,
                state.stroke_alpha,
            )
        };
        assert_eq!(paint.light, [light.r, light.g, light.b], "{what}: light");
        assert_eq!(paint.wide, [wide.r, wide.g, wide.b], "{what}: wide");
        assert_eq!(paint.ink, ink, "{what}: ink");
        assert_eq!(paint.family, family, "{what}: family");
        assert_eq!(&paint.space, space, "{what}: space");
        assert_eq!(&paint.pattern, pattern, "{what}: pattern");
        assert_eq!(paint.alpha.to_bits(), alpha.to_bits(), "{what}: alpha");
    }

    /// `line` is `state`'s line parameters, field by field.
    fn assert_line(line: Option<&LineState>, state: &GraphicsState, what: &str) {
        let line = line.unwrap_or_else(|| panic!("{what}: a line"));
        assert_eq!(
            line.width.to_bits(),
            state.line_width.to_bits(),
            "{what}: width"
        );
        assert_eq!(line.cap, state.line_cap, "{what}: cap");
        assert_eq!(line.join, state.line_join, "{what}: join");
        assert_eq!(
            line.miter_limit.to_bits(),
            state.miter_limit.to_bits(),
            "{what}: miter limit"
        );
        assert_eq!(line.dashes, state.dashes, "{what}: dashes");
        assert_eq!(
            line.dash_phase.to_bits(),
            state.dash_phase.to_bits(),
            "{what}: phase"
        );
    }

    /// What every item carries from the state of the event it was made
    /// from, whatever its kind.
    fn assert_state(item: &PathItem, state: &GraphicsState, what: &str) {
        let m = state.ctm;
        assert_eq!(item.ctm, [m.a, m.b, m.c, m.d, m.e, m.f], "{what}: CTM");
        // The two enums name the same sixteen modes.
        assert_eq!(
            format!("{:?}", item.blend),
            format!("{:?}", state.blend),
            "{what}: blend"
        );
        assert_eq!(item.soft_masked, state.soft_masked, "{what}: soft mask");
    }

    /// **Every item equals its recorded event** (FT-26.2): walking the
    /// display list's calls in recording order, each fill, stroke and clip is
    /// the next item, whose segments, rule, paints — light, wide and ink,
    /// family, space and pattern names, alpha — line state, blend mode and CTM
    /// are the event's, field by field; and a fill followed at once by a
    /// stroke of the same path is one item, which takes both.
    #[test]
    fn every_item_equals_its_recorded_event() {
        let doc = fields_page();
        let page = doc.page(0).expect("a page");
        let list = page.display_list();
        assert!(list.is_retained());
        let read = list.vector_data(&VectorOptions::default());
        assert!(read.warnings.is_empty(), "{:?}", read.warnings);

        let events = list.content();
        let mut items = read.items.iter();
        let (mut at, mut pairs) = (0usize, 0usize);
        while let Some(event) = events.get(at) {
            at += 1;
            let what = format!("event {}", at - 1);
            match event {
                Event::FillPath {
                    path,
                    even_odd,
                    state,
                } => {
                    let state = state.as_deref().expect("a recorded state");
                    let item = items.next().expect("an item for each fill");
                    assert_eq!(&item.segments, path, "{what}: segments");
                    assert_eq!(item.even_odd, *even_odd, "{what}: rule");
                    assert_paint(item.fill.as_ref(), state, true, &what);
                    assert_state(item, state, &what);
                    match events.get(at) {
                        Some(Event::StrokePath {
                            path: stroked,
                            state: stroke,
                        }) if stroked == path => {
                            let stroke = stroke.as_deref().expect("a recorded state");
                            assert_eq!(item.kind, ItemKind::FillStroke, "{what}");
                            assert_paint(item.stroke.as_ref(), stroke, false, &what);
                            assert_line(item.line.as_ref(), stroke, &what);
                            assert_state(item, stroke, &what);
                            at += 1;
                            pairs += 1;
                        }
                        _ => {
                            assert_eq!(item.kind, ItemKind::Fill, "{what}");
                            assert!(item.stroke.is_none() && item.line.is_none(), "{what}");
                        }
                    }
                }
                Event::StrokePath { path, state } => {
                    let state = state.as_deref().expect("a recorded state");
                    let item = items.next().expect("an item for each stroke");
                    assert_eq!(item.kind, ItemKind::Stroke, "{what}");
                    assert_eq!(&item.segments, path, "{what}: segments");
                    assert!(!item.even_odd && item.fill.is_none(), "{what}");
                    assert_paint(item.stroke.as_ref(), state, false, &what);
                    assert_line(item.line.as_ref(), state, &what);
                    assert_state(item, state, &what);
                }
                Event::ClipPath {
                    path,
                    even_odd,
                    state,
                } => {
                    let state = state.as_deref().expect("a recorded state");
                    let item = items.next().expect("an item for each clip");
                    assert_eq!(item.kind, ItemKind::Clip, "{what}");
                    assert_eq!(&item.segments, path, "{what}: segments");
                    assert_eq!(item.even_odd, *even_odd, "{what}: rule");
                    assert!(
                        item.fill.is_none() && item.stroke.is_none() && item.line.is_none(),
                        "{what}: a clip paints nothing"
                    );
                    assert_state(item, state, &what);
                }
                _ => {}
            }
        }
        assert!(items.next().is_none(), "no item past the events");
        assert_eq!(pairs, 2, "`B` and `B*` are an item each");

        // The page shows each field with a value other than its initial one,
        // so the comparison above compared something.
        let all = &read.items;
        let fills = || all.iter().filter_map(|i| i.fill.as_ref());
        let lines = || all.iter().filter_map(|i| i.line.as_ref());
        assert!(fills().any(|p| p.ink.is_some()), "an ink");
        assert!(fills().any(|p| p.family == ColorFamily::Rgb), "a family");
        assert!(
            fills().any(|p| p.space.as_deref() == Some(b"CS0")),
            "a space"
        );
        assert!(
            fills().any(|p| p.pattern.as_deref() == Some(b"P0")),
            "a pattern"
        );
        assert!(fills().any(|p| p.alpha == 0.5), "an alpha");
        assert!(
            all.iter().any(|i| i.blend == BlendMode::Multiply),
            "a blend"
        );
        assert!(lines().any(|l| l.dashes == [2.0, 1.0] && l.dash_phase == 0.5));
        assert!(lines().any(|l| l.cap == LineCap::Square && l.join == LineJoin::Bevel));
        assert!(lines().any(|l| l.miter_limit == 10.0));
        assert!(all.iter().any(|i| i.kind == ItemKind::Fill && i.even_odd));
        assert!(all.iter().any(|i| i.kind == ItemKind::Clip && i.even_odd));
        assert!(all.iter().any(|i| i
            .segments
            .iter()
            .any(|s| matches!(s, PathSegment::CurveTo { .. }))));
        assert!(all
            .iter()
            .any(|i| i.ctm == [0.0, 1.0, -1.0, 0.0, 150.0, 0.0]));
    }

    /// A stroke's width on the page is its user-space width through the CTM:
    /// exact under a uniform scale, the geometric mean of the two under one
    /// that is not; and a stroke's box is grown by half of it.
    #[test]
    fn a_strokes_page_width_carries_its_width_through_the_ctm() {
        let doc = fields_page();
        let read = doc
            .page(0)
            .expect("a page")
            .vector_data(&VectorOptions::default());
        let strokes: Vec<&PathItem> = read
            .items
            .iter()
            .filter(|i| i.kind == ItemKind::Stroke)
            .collect();
        // `3 w` under `2 0 0 2`: six points; under `2 0 0 8`, `√16 · 3`.
        assert_eq!(strokes[0].page_width(), Some(6.0));
        let skewed = strokes
            .iter()
            .find(|i| i.ctm == [2.0, 0.0, 0.0, 8.0, 0.0, 0.0])
            .expect("the unevenly scaled stroke");
        assert_eq!(skewed.page_width(), Some(12.0));
        // `20 0 m 30 0 l` under `2 0 0 2 10 10`: (50, 10) to (70, 10), grown
        // by three on every side.
        assert_eq!(strokes[0].bbox, Some((47.0, 7.0, 73.0, 13.0)));
        assert!(read
            .items
            .iter()
            .filter(|i| i.kind != ItemKind::Stroke && i.kind != ItemKind::FillStroke)
            .all(|i| i.page_width().is_none()));
        // A fill's box is its points', and every item here has one.
        let first = &read.items[0];
        assert_eq!(first.kind, ItemKind::Fill);
        assert_eq!(first.bbox, Some((10.0, 10.0, 30.0, 30.0)));
        assert!(read.items.iter().all(|i| i.bbox.is_some()));
    }

    /// A list that is not retained is interpreted directly, with its
    /// recorder's answers, and reads what a retained list of the same page
    /// replays: every item, every scope and every warning, with its
    /// annotations and without.
    #[test]
    fn a_list_not_retained_reads_what_a_retained_list_reads() {
        let doc = fields_page();
        let page = doc.page(0).expect("a page");
        let retained = page.display_list();
        let direct = crate::display::not_retained(&page);
        assert!(retained.is_retained() && !direct.is_retained());
        for annotations in [false, true] {
            let options = VectorOptions {
                annotations,
                ..VectorOptions::default()
            };
            assert_eq!(
                retained.vector_data(&options),
                direct.vector_data(&options),
                "annotations {annotations}"
            );
        }
    }

    /// The budget cuts the items where the next one would pass it, in the
    /// order painted, counts every item painted, and says so; a budget above
    /// [`MAX_VECTOR_BYTES`] is read as the cap.
    #[test]
    fn the_budget_keeps_a_prefix_and_counts_what_was_painted() {
        let doc = fields_page();
        let page = doc.page(0).expect("a page");
        let whole = page.vector_data(&VectorOptions::default());
        let first: usize = whole.items.iter().take(3).map(item_bytes).sum();
        let cut = page.vector_data(&VectorOptions {
            max_bytes: first,
            ..VectorOptions::default()
        });
        assert_eq!(cut.items, whole.items[..3]);
        assert_eq!(
            cut.warnings,
            vec![VectorWarning::Truncated {
                kept: 3,
                painted: whole.items.len()
            }]
        );
        let device = VectorDevice::new(&VectorOptions {
            max_bytes: usize::MAX,
            ..VectorOptions::default()
        });
        assert_eq!(device.budget, MAX_VECTOR_BYTES);
    }

    /// The set each of `boxes` is in once those that meet are joined, as its
    /// lowest item, in the order of the boxes: by the sweep, and by comparing
    /// every box with every other.
    fn sets_of(boxes: &[Padded]) -> (Vec<usize>, Vec<usize>) {
        let items = boxes.iter().map(|(item, _)| item + 1).max().unwrap_or(0);
        let read = |mut parent: Vec<usize>| -> Vec<usize> {
            let sets = boxes.iter().map(|(item, _)| root_of(&mut parent, *item));
            sets.collect()
        };
        let mut swept: Vec<usize> = (0..items).collect();
        join_what_meets(boxes, &mut swept);
        let mut every: Vec<usize> = (0..items).collect();
        for (i, (a, x)) in boxes.iter().enumerate() {
            for (b, y) in &boxes[i + 1..] {
                if x.0 <= y.2 && y.0 <= x.2 && x.1 <= y.3 && y.1 <= x.3 {
                    join(&mut every, *a, *b);
                }
            }
        }
        (read(swept), read(every))
    }

    /// **The sweep joins exactly what meets** (FT-26.3): over boxes on a coarse
    /// lattice, so that many share an edge, a corner or a whole side, and some
    /// are lines or points, the sets are those of comparing every box with
    /// every other. Two boxes at every place that they can have to each other
    /// are one set where they meet, edges included, and two where they do not;
    /// thousands of small crowds hold what joins only through others, and what
    /// is between two of them or was there before them; and the greater ones
    /// a tree of many levels.
    #[test]
    fn the_sweep_joins_exactly_what_meets() {
        let spans: Vec<(f64, f64)> = (0..5_u8)
            .flat_map(|from| (from..5).map(move |to| (f64::from(from), f64::from(to))))
            .collect();
        let mut met = 0;
        for x in &spans {
            for y in &spans {
                for across in &spans {
                    for up in &spans {
                        let boxes = [
                            (0, (x.0, y.0, x.1, y.1)),
                            (1, (across.0, up.0, across.1, up.1)),
                        ];
                        let (swept, every) = sets_of(&boxes);
                        assert_eq!(swept, every, "{boxes:?}");
                        met += usize::from(swept == [0, 0]);
                    }
                }
            }
        }
        // Of the spans of five places, two meet in 155 of their 225 orders.
        assert_eq!(met, 155 * 155);

        let mut state = 0x2603_u32;
        let mut next = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            f64::from((state >> 16) % below)
        };
        let small = (0..6_000).map(|n| (3 + n % 10, [2, 3, 6, 9][n % 4]));
        let great = [
            (0usize, 1u32),
            (1, 4),
            (40, 6),
            (300, 40),
            (300, 4),
            (900, 9),
        ];
        for (count, side) in small.chain(great) {
            let boxes: Vec<Padded> = (0..count)
                .map(|index| {
                    let (x, y) = (next(side * 4), next(side * 4));
                    let (w, h) = (next(side), next(side));
                    // Items are numbered apart from their places in the list,
                    // as the sweep's callers number them.
                    (index * 3 + 1, (x, y, x + w, y + h))
                })
                .collect();
            let (swept, every) = sets_of(&boxes);
            assert_eq!(swept, every, "{boxes:?}");
        }
    }

    /// **What meets is joined in the time and the room of the boxes, not of
    /// the pairs of them**: fifty thousand boxes on one another, as many that
    /// lie across one another as a net does, as many of which each tall one
    /// passes all the long ones, and as many that touch only the next, are one
    /// set each. In the first of them more than a thousand million pairs meet.
    #[test]
    fn a_crowd_of_boxes_is_joined_without_its_pairs() {
        /// The box of an item by its number and how many there are.
        type Shape = fn(f64, f64) -> Extent;

        const MANY: usize = 50_000;
        let at = |n: usize| n as f64;
        let shapes: [(&str, Shape); 4] = [
            ("on one another", |n, all| (n, n, all + n, all + n)),
            ("a net", |n, all| {
                if n % 2.0 == 0.0 {
                    (0.0, n, all, n)
                } else {
                    (n, 0.0, n, all)
                }
            }),
            ("passed by tall ones", |n, all| {
                if n < all / 2.0 {
                    (0.0, 3.0 * n, 9.0 * all, 3.0 * n + 1.0)
                } else {
                    (3.0 * n, 0.0, 3.0 * n + 1.0, 3.0 * all)
                }
            }),
            ("a chain", |n, _| (n, n, n + 1.0, n + 1.0)),
        ];
        for (name, shape) in shapes {
            let boxes: Vec<Padded> = (0..MANY).map(|n| (n, shape(at(n), at(MANY)))).collect();
            let mut parent: Vec<usize> = (0..MANY).collect();
            join_what_meets(&boxes, &mut parent);
            let apart = (0..MANY).filter(|n| root_of(&mut parent, *n) != 0).count();
            assert_eq!(apart, 0, "{name}");
        }
    }

    /// **Drawings are listed by their first item, each joined at its lowest**
    /// (FT-26.3): a chain of items joined from its far end still lists its
    /// items in item order under the drawing its first item opens, an item
    /// that joins nothing is a drawing of its own, and the box is the union
    /// of the members' visible boxes.
    #[test]
    fn drawings_are_listed_by_their_first_item() {
        let item = |x0: f64, x1: f64| PathItem {
            kind: ItemKind::Fill,
            segments: Vec::new(),
            even_odd: false,
            fill: None,
            stroke: None,
            line: None,
            ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            blend: BlendMode::Normal,
            soft_masked: false,
            soft_mask: None,
            clips: Vec::new(),
            scopes: Vec::new(),
            glyph: false,
            bbox: Some((x0, 0.0, x1, 10.0)),
            visible: Some((x0, 0.0, x1, 10.0)),
        };
        let page = VectorPage {
            // 0 and 3 meet only through 2, which 1 is far from.
            items: vec![
                item(0.0, 10.0),
                item(100.0, 110.0),
                item(14.0, 24.0),
                item(28.0, 38.0),
            ],
            ..VectorPage::default()
        };
        let drawings = drawings(&page, (0.0, 0.0, 1000.0, 1000.0));
        assert_eq!(
            drawings,
            [
                Drawing {
                    items: vec![0, 2, 3],
                    bbox: (0.0, 0.0, 38.0, 10.0),
                },
                Drawing {
                    items: vec![1],
                    bbox: (100.0, 0.0, 110.0, 10.0),
                },
            ]
        );
    }
}
