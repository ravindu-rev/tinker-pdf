//! The images a page draws, with their samples as decoded and the colour
//! space they are in, behind [`Page::images`].
//!
//! Feature documentation: `docs/features/content-and-text.md`.
//!
//! # Why neither existing type is this one
//!
//! The renderer's `DecodedImage` is converted colour by the time it exists:
//! the colour conversion is the last step of the decode, so a CMYK scan, an
//! indexed palette and a spot-colour separation all arrive as three bytes a
//! pixel, or a one-bit image as its two converted colours, and the space they
//! were in is gone. The writer's `ImageData` is the other
//! direction — what a caller hands the builder — and carries no placement and
//! no reference. [`PageImage`] is the read side's own: the samples **before**
//! any conversion, the space they were written in, and where the page put
//! them.
//!
//! # One decode, not two
//!
//! The samples come from the same functions the renderer's decode calls —
//! `stream_samples`, `jpeg_samples`, `jpx_samples` and `inline_samples` in
//! `resources.rs`, each split out of the renderer's path for this — so a
//! filter chain, a fax's polarity or a JBIG2 inversion is one rule read in
//! one place. What the renderer does *after* them (`/Decode`, the colour
//! conversion, masks) is not done here: those are reported, not applied.
//!
//! # What is walked
//!
//! The page's content and every form XObject it draws, through the same
//! interpreter the renderer and the text extractor use, with a device that
//! follows form scopes the way the renderer's does; the cell of each tiling
//! pattern a fill, a stroke or a glyph paints with; and the group of each soft
//! mask a `gs` installs, which the interpreter runs at that `gs` once the
//! device accepts it (11.6.5.2); and after the content, the normal appearance
//! of each annotation a render with the default options draws, walked by the
//! code [`Page::render`] draws annotations with (`annots::draw`: the `/AS`
//! state, 12.5.5's fit onto `/Rect`, the appearance's own `/Resources`).
//! [`PageImage::paths`] says which drew each placement.
//!
//! # The space as stated and the space as painted
//!
//! A scope's `/DefaultGray`, `/DefaultRGB` and `/DefaultCMYK` (8.6.5.6) put a
//! space in for each device space an image states, and the renderer draws
//! the samples in it. [`PageImage::color_space`] stays the stated space and
//! [`PageImage::substituted_space`] says what was put in, read by the same
//! rules the renderer's painted reading follows, so an XObject one page draws
//! under a default and a form draws without one is two entries, one for each
//! space.

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_content::{
    interpret, Device, FontSource, Glyph, GraphicsState, ImageRef, MaskGroup, Matrix, PathSegment,
};
use tinker_pdf_cos::ObjRef;

use crate::annots::{self, AppearanceDevice};
use crate::resources::{Operation, PageResources};
use crate::stats::{Stats, Work};
use crate::Page;

/// One image a page draws (8.9), with its samples and the space they are in.
///
/// **The samples are not converted.** They are the image's samples as its
/// filters leave them: rows from the top, each row padded to a whole byte,
/// [`Self::components`] values a pixel interleaved, [`Self::bits_per_component`]
/// bits a value, sixteen-bit values big-endian — 8.9.3's layout, which is the
/// layout the stream itself has once decoded. `/Decode` is carried in
/// [`Self::decode`] and not applied, and no colour space has been evaluated.
///
/// Three codecs describe themselves rather than the dictionary, and their
/// samples are what the decoder produces, as [`Self::codec`] says:
///
/// - **`/DCTDecode`**: eight bits a component, the frame's own components —
///   YCbCr already turned into RGB and an Adobe-inverted CMYK already turned
///   back into ink values, which are the decoder's to undo;
/// - **`/JPXDecode`**: the codestream's own components at its own precision,
///   8 or 16 bits (8.9.5.4 makes `/BitsPerComponent` meaningless here), an
///   opacity channel the file carried kept apart in [`Self::opacity`] and
///   colour a premultiplied channel multiplied listed as decoded;
/// - **`/CCITTFaxDecode` and `/JBIG2Decode`**: one bit a pixel whatever the
///   dictionary said, in PDF's polarity (0 is black under `/DeviceGray`),
///   which for JBIG2 is the inverse of T.88's own.
///
/// A stream shorter than its geometry needs is reported as it is — the
/// samples are then fewer than `width × height` asks for — and one longer is
/// cut to the geometry. An image that could not be decoded at all is still
/// listed, with no samples and [`Self::refused`] saying why (ruling 2); one
/// that decoded only with a leniency says which in [`Self::warnings`]
/// (ruling 10).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PageImage {
    /// The image XObject's reference, or `None` for an inline image (8.9.7).
    pub reference: Option<ObjRef>,
    /// The resource name the page first drew it under, or empty for an
    /// inline image and for a mask.
    pub name: Vec<u8>,
    /// Width in samples.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// Bits a value in [`Self::samples`]: 1, 2, 4, 8 or 16.
    pub bits_per_component: u8,
    /// Values a pixel in [`Self::samples`].
    pub components: u8,
    /// The colour space, as the image states it — `None` for a stencil mask
    /// (8.9.6.2), which has none, and for a JPEG 2000 image whose dictionary
    /// leaves the space to the codestream (8.9.5.4). Where the drawing's
    /// scope puts a default space in for a device space in it,
    /// [`Self::substituted_space`] says what the samples are drawn in.
    pub color_space: Option<ImageSpace>,
    /// The stated space with each device space in it that the drawing's
    /// scope remaps (8.6.5.6) replaced by the scope's default, described as
    /// any space is: an image in `[/Indexed /DeviceRGB …]` under a
    /// `/DefaultRGB [/ICCBased …]` is `Indexed` over that profile. `None`
    /// where nothing was replaced — a scope with no default, an image in no
    /// device space, a refused default, a stencil, a mask and a soft mask —
    /// so a page with no default lists exactly what it lists without one.
    /// [`Self::sample_space`] answers whichever the samples are in.
    pub substituted_space: Option<ImageSpace>,
    /// `/Decode` as written, one `(min, max)` a component, or empty when the
    /// dictionary has none (8.9.5.2). Not applied to the samples.
    pub decode: Vec<(f64, f64)>,
    /// Whether this is a stencil mask, `/ImageMask true` (8.9.6.2): one bit a
    /// pixel, painted in the fill colour where the sample is 0.
    pub stencil: bool,
    /// The samples, laid out as the type's documentation says.
    pub samples: Vec<u8>,
    /// Which decoder produced the samples.
    pub codec: SampleCodec,
    /// `/Mask`: a colour-key range per component (8.9.6.4) or a stencil mask
    /// image (8.9.6.3).
    pub mask: Option<ImageMask>,
    /// `/SMask`: the soft mask image whose samples are this one's opacity
    /// (11.6.5.3).
    pub soft_mask: Option<Box<PageImage>>,
    /// A JPEG 2000 image's own opacity channel, where its codestream's `cdef`
    /// box types one (T.800 I.5.3.6), as the decoder produced it beside
    /// [`Self::samples`] and with what `/SMaskInData` says of it (8.9.5.4);
    /// `None` for every other image and for a codestream with none. Listed
    /// whatever `/SMaskInData` says: what the channel is *for* is the
    /// dictionary's rule, which the page applies and this reports.
    pub opacity: Option<ImageOpacity>,
    /// Where the page draws it: the current transformation matrix at each
    /// `Do` or `BI`, as `[a b c d e f]`, mapping the image's unit square into
    /// the page's default user space (8.9.5.2). One entry per drawing, in
    /// content order, so an image drawn twice is listed once with two.
    pub placements: Vec<[f64; 6]>,
    /// What drew each of [`Self::placements`], one each, in the same order:
    /// the page's content, the cell of a tiling pattern the page paints
    /// with, whose placement is the origin cell's, the group of a soft mask a
    /// `gs` installs, or an annotation's normal appearance. Empty for a mask.
    pub paths: Vec<ImagePath>,
    /// Why the samples could not be decoded, when they could not.
    pub refused: Option<String>,
    /// What the decoder tolerated to produce [`Self::samples`] — a fax row
    /// that did not decode and was replicated from the one above, a JBIG2
    /// segment skipped, a JPEG 2000 codestream cut short, a Flate stream
    /// cut short before the samples or the codec — each named as
    /// [`crate::RenderWarning::DamagedImage`]'s `reason` names it when the
    /// page is rendered, and each once. Empty for a clean decode (ruling 10):
    /// an image decoded with a leniency is listed with its samples, and this
    /// is what tells it from one that needed none. A mask's own warnings are
    /// on the mask. After them, why a default the image's scope refused for a
    /// device space it is drawn in was refused, as
    /// [`crate::RenderWarning::RepairedColorSpace`]'s `reason` names it
    /// (`DefaultSpaceFamily`, `DefaultSpaceComponents`,
    /// `DefaultSpaceUnreadable`): the samples are then in the device space.
    pub warnings: Vec<String>,
}

impl PageImage {
    /// The space the samples are drawn in: [`Self::substituted_space`] where
    /// the drawing's scope put a default in, [`Self::color_space`]
    /// otherwise.
    #[must_use]
    pub fn sample_space(&self) -> Option<&ImageSpace> {
        self.substituted_space
            .as_ref()
            .or(self.color_space.as_ref())
    }
}

/// A JPEG 2000 image's own opacity channel (8.9.5.4), as its codestream
/// carries it: [`PageImage::opacity`].
///
/// The channel is the decoder's, one sample a pixel in the layout of
/// [`PageImage::samples`] — rows from the top, at the image's
/// [`PageImage::bits_per_component`], sixteen-bit values big-endian — and
/// nothing has been done with it: the colour samples are not divided by it
/// where `cdef` says they were multiplied, as `/Decode` is not applied to
/// them, and it is not applied as a mask. [`ImageOpacity::premultiplied`] and
/// [`ImageOpacity::smask_in_data`] say what a reader does with it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageOpacity {
    /// One sample a pixel, as the decoder produced it.
    pub samples: Vec<u8>,
    /// Whether `cdef` typed the channel 2 rather than 1 (T.800 I.5.3.6): the
    /// codestream's colour has already been multiplied by it, and
    /// [`PageImage::samples`] holds that colour as decoded.
    pub premultiplied: bool,
    /// `/SMaskInData` as the image's dictionary writes it (Table 89), or
    /// `None` where it writes none, as an integer: 0, its default, has the
    /// page ignore the channel, 1 draw with it as the image's soft mask, and
    /// 2 draw with it after dividing the colour by it.
    pub smask_in_data: Option<i64>,
}

/// What drew a placement of a [`PageImage`] ([`PageImage::paths`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImagePath {
    /// The page's content: its stream, a form it runs, or a Type 3 glyph's
    /// procedure. The placement is where it is drawn.
    Content,
    /// The cell of a tiling pattern (8.7.3) that a fill, a stroke or a glyph
    /// on the page paints with. The placement is the cell's at the pattern
    /// space's origin, in default user space, and the pattern repeats it
    /// `xstep` across and `ystep` up in pattern space, through the pattern's
    /// `/Matrix`; how many cells the painted area shows is the renderer's
    /// business, not the list's.
    TilingCell {
        /// The pattern's stream.
        pattern: ObjRef,
        /// `/XStep`.
        xstep: f64,
        /// `/YStep`.
        ystep: f64,
    },
    /// The group of a soft mask (11.6.5) that a `gs` on the page installs:
    /// the transparency group XObject its `/SMask` dictionary's `/G` names,
    /// which the interpreter runs at that `gs` (11.6.5.2). The placement is
    /// where the group draws the image there — its `cm` onto `/G`'s
    /// `/Matrix` onto the CTM at the `gs` — in default user space; the mask
    /// it makes shapes what the page paints after, and the image is not
    /// painted itself.
    SoftMask {
        /// The group's stream, `/G`.
        group: ObjRef,
    },
    /// The normal appearance of an annotation (12.5.5), drawn after the
    /// page's content as [`Page::render`] draws it with the default options:
    /// the stream `/AS` selects, fitted onto `/Rect` by 12.5.5's algorithm,
    /// its names resolved in its own `/Resources`. The placement is where the
    /// appearance draws the image, in default user space. An annotation the
    /// render does not draw — its flags (12.5.3), a pop-up, its `/OC` under
    /// the default configuration, no normal appearance — draws nothing here.
    Annotation {
        /// Its position in the page's `/Annots`, as
        /// [`Page::render_annotation`] counts it.
        index: usize,
    },
}

/// Which decoder produced a [`PageImage`]'s samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleCodec {
    /// The stream's filters, whatever they were, produced the samples
    /// directly — flate, LZW, run-length, ASCII, or none.
    Stream,
    /// `/DCTDecode` (7.4.8).
    Dct,
    /// `/JPXDecode` (7.4.9).
    Jpx,
    /// `/CCITTFaxDecode` (7.4.6).
    CcittFax,
    /// `/JBIG2Decode` (7.4.7).
    Jbig2,
}

/// A colour space as an image states it (8.6), with what an extractor needs
/// to interpret its samples — the names, the profile, the palette — and
/// nothing evaluated.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImageSpace {
    /// `/DeviceGray`.
    DeviceGray,
    /// `/DeviceRGB`.
    DeviceRgb,
    /// `/DeviceCMYK`.
    DeviceCmyk,
    /// `[/CalGray << ... >>]` (8.6.5.2).
    CalGray {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Gamma`.
        gamma: f64,
    },
    /// `[/CalRGB << ... >>]` (8.6.5.3).
    CalRgb {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Gamma`, one per component.
        gamma: [f64; 3],
        /// `/Matrix`, as Table 64 writes it, column by column.
        matrix: [f64; 9],
    },
    /// `[/Lab << ... >>]` (8.6.5.4).
    Lab {
        /// `/WhitePoint`.
        white: [f64; 3],
        /// `/Range`: `[amin amax bmin bmax]`.
        range: [f64; 4],
    },
    /// `[/ICCBased stream]` (8.6.5.5): the profile's bytes, as embedded.
    Icc {
        /// `/N`.
        components: u8,
        /// The profile, decoded from its stream; empty when the stream would
        /// not decode.
        profile: Vec<u8>,
        /// `/Alternate`, when the stream names one.
        alternate: Option<Box<ImageSpace>>,
    },
    /// `[/Indexed base hival lookup]` (8.6.6.3): each sample an index into
    /// `lookup`, which holds `base`'s components for each of `high + 1`
    /// entries.
    Indexed {
        /// The space the table's entries are in.
        base: Box<ImageSpace>,
        /// `hival`, the largest index.
        high: u8,
        /// The table, as stored.
        lookup: Vec<u8>,
    },
    /// `[/Separation name alternate tint]` (8.6.6.4): each sample one tint of
    /// the named colorant.
    Separation {
        /// The colorant's name.
        colorant: Vec<u8>,
        /// The space the tint transform maps into.
        alternate: Box<ImageSpace>,
    },
    /// `[/DeviceN [names] alternate tint ...]` (8.6.6.5): each sample one tint
    /// per colorant, in this order.
    DeviceN {
        /// The colorants' names.
        colorants: Vec<Vec<u8>>,
        /// The space the tint transform maps into.
        alternate: Box<ImageSpace>,
    },
    /// A space this reader could not describe: the family name as written,
    /// or empty when there was not even a name.
    Unreadable {
        /// The name the space was given.
        family: Vec<u8>,
    },
}

impl ImageSpace {
    /// Colour components a sample of this space has, where the space says.
    ///
    /// One for `/Indexed`, whose sample is an index whatever its base.
    #[must_use]
    pub fn components(&self) -> Option<u8> {
        match self {
            ImageSpace::DeviceGray
            | ImageSpace::CalGray { .. }
            | ImageSpace::Indexed { .. }
            | ImageSpace::Separation { .. } => Some(1),
            ImageSpace::DeviceRgb | ImageSpace::CalRgb { .. } | ImageSpace::Lab { .. } => Some(3),
            ImageSpace::DeviceCmyk => Some(4),
            ImageSpace::Icc { components, .. } => Some(*components),
            ImageSpace::DeviceN { colorants, .. } => u8::try_from(colorants.len()).ok(),
            ImageSpace::Unreadable { .. } => None,
        }
    }
}

/// An image's `/Mask` (8.9.6).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImageMask {
    /// 8.9.6.4 colour-key masking: an inclusive `(min, max)` range of raw
    /// sample values per component. A pixel inside every range is not
    /// painted.
    ColorKey(Vec<(u32, u32)>),
    /// 8.9.6.3: a stencil mask image, painted where its samples are 0.
    Stencil(Box<PageImage>),
}

/// The device that collects images as the interpreter reaches them.
///
/// It keeps its own resource scope and swaps it at a form's `begin_form` and
/// `end_form`, as the renderer's device does, because an image named inside a
/// form is named in the form's `/Resources` and not the page's — at a soft
/// mask's `begin_soft_mask` and `end_soft_mask`, for its group's, and at an
/// annotation's appearance's `push_scope` and `pop_scope`, for its own.
struct Collector {
    scope: Arc<PageResources>,
    outer: Vec<Option<Arc<PageResources>>>,
    images: Vec<PageImage>,
    /// Where each XObject already listed sits in `images`, one entry for each
    /// space a scope drew it in, so one drawn twice in one space gains a
    /// placement rather than a second decode.
    listed: BTreeMap<ObjRef, Vec<usize>>,
    /// The tiling cells walked: each pattern's stream, and the scope its
    /// content named resources in — `None` for the pattern's own — held so
    /// that no other scope is ever taken for it. A cell is walked once for
    /// each, however often it is painted, and a cell that paints with its
    /// own pattern is not walked again (ruling 1).
    walked: Vec<(ObjRef, Option<Arc<PageResources>>)>,
    /// The tiling cells and soft masks' groups being run, innermost last:
    /// what an image drawn now was drawn by ([`ImagePath`]).
    paths: Vec<ImagePath>,
    /// What draws an image no cell or group being run draws: the content,
    /// and from the first annotation on, the annotation being drawn.
    base: ImagePath,
}

#[cfg(test)]
thread_local! {
    /// How many tiling cells [`Collector::walk_cell`] has walked on this
    /// thread, for the test that holds it to once a cell.
    static CELL_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Collector {
    /// Walks the cell of the tiling pattern `name` selects in the current
    /// scope, painted under `state`, unless it has been walked in that scope
    /// already or the walk is as deep as a render nests patterns
    /// ([`tinker_pdf_render::MAX_PATTERN_DEPTH`]): its content interpreted
    /// from the cell at pattern space's origin — `/Matrix` onto the painting
    /// stream's pattern space, where the renderer anchors the lattice
    /// (8.7.2) — in the pattern's own `/Resources` or the painting scope
    /// (8.7.3.2), every image it draws placed by it.
    fn walk_cell(&mut self, name: &[u8], state: &GraphicsState) {
        let deep = self
            .paths
            .iter()
            .filter(|path| matches!(path, ImagePath::TilingCell { .. }))
            .count();
        if u32::try_from(deep).unwrap_or(u32::MAX) >= tinker_pdf_render::MAX_PATTERN_DEPTH {
            return;
        }
        let Some(walk) = self.scope.cell_walk(name) else {
            return;
        };
        let painting = walk.own.is_none().then(|| Arc::clone(&self.scope));
        let seen = self.walked.iter().any(|(pattern, scope)| {
            *pattern == walk.reference
                && match (scope, &painting) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if seen {
            return;
        }
        self.walked.push((walk.reference, painting));
        let origin = walk.tiling.matrix.then(&state.pattern_space);
        if !origin.is_finite() {
            return;
        }
        #[cfg(test)]
        CELL_WALKS.with(|walks| walks.set(walks.get() + 1));
        let cell_scope = walk.own.unwrap_or_else(|| Arc::clone(&self.scope));
        let outer = std::mem::replace(&mut self.scope, Arc::clone(&cell_scope));
        self.paths.push(ImagePath::TilingCell {
            pattern: walk.reference,
            xstep: walk.tiling.xstep,
            ystep: walk.tiling.ystep,
        });
        interpret(&walk.content, origin, self, &*cell_scope);
        self.paths.pop();
        self.scope = outer;
    }

    /// What draws an image now: the innermost cell walked or mask group run,
    /// or the content or the annotation being drawn.
    fn path(&self) -> ImagePath {
        self.paths.last().copied().unwrap_or(self.base)
    }
}

impl Device for Collector {
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        let m = state.ctm;
        let placement = [m.a, m.b, m.c, m.d, m.e, m.f];
        let path = self.path();
        if image.inline {
            if let Some(mut found) = self
                .scope
                .extract_inline(&image.inline_dict, &image.inline_data)
            {
                found.placements.push(placement);
                found.paths.push(path);
                self.images.push(found);
            }
            return;
        }
        let Some((dict, reference)) = self.scope.xobject(&image.name) else {
            return;
        };
        let space = self.scope.image_substitute(&dict);
        let seen = self.listed.get(&reference).and_then(|at| {
            at.iter()
                .copied()
                .find(|at| self.images[*at].substituted_space == space)
        });
        if let Some(at) = seen {
            self.images[at].placements.push(placement);
            self.images[at].paths.push(path);
            return;
        }
        let Some(mut found) = self.scope.extract_image(&dict, reference, &image.name) else {
            return;
        };
        found.placements.push(placement);
        found.paths.push(path);
        self.listed
            .entry(reference)
            .or_default()
            .push(self.images.len());
        self.images.push(found);
    }

    // 8.7.3: a tiling pattern's cell draws where a fill, a stroke or a glyph
    // paints with it, so each paint is where its cell is walked.
    fn fill_path(&mut self, _path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        if let Some(name) = &state.fill_pattern {
            self.walk_cell(name, state);
        }
    }

    fn stroke_path(&mut self, _path: &[PathSegment], state: &GraphicsState) {
        if let Some(name) = &state.stroke_pattern {
            self.walk_cell(name, state);
        }
    }

    fn show_glyph(&mut self, _glyph: &Glyph, state: &GraphicsState) {
        let mode = state.text.render_mode;
        if mode.fills() {
            if let Some(name) = &state.fill_pattern {
                self.walk_cell(name, state);
            }
        }
        if mode.strokes() {
            if let Some(name) = &state.stroke_pattern {
                self.walk_cell(name, state);
            }
        }
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        let nested = FontSource::form_scope(&*self.scope, name);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
        true
    }

    fn end_form(&mut self, _id: u64) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    // 11.6.5.2: a soft mask's group is run at the `gs` that installs it, and
    // accepting it is what makes the interpreter run it. The group is a form
    // XObject, so it names what its own `/Resources` hold, or what the scope
    // that set the `gs` holds where it has none (8.10.1) — the question the
    // interpreter asks the scope at the same seam.
    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        // `/G` is a reference, or the `gs` sets no mask, and `Form::stream`
        // packs it as `structure::stream_id` does: the object's number above
        // the low sixteen bits, its generation in them. A group with no
        // identity is not one a page's `gs` names, and is not run.
        if mask.form.stream == 0 {
            return false;
        }
        let Ok(num) = u32::try_from(mask.form.stream >> 16) else {
            return false;
        };
        let group = ObjRef::new(num, (mask.form.stream & 0xFFFF) as u16);
        let nested = FontSource::mask_scope(&*self.scope, mask.form.stream);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
        self.paths.push(ImagePath::SoftMask { group });
        true
    }

    fn end_soft_mask(&mut self) {
        self.paths.pop();
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    // Table 121: an image a Type 3 glyph's procedure draws is named in its
    // font's own `/Resources` where it has them.
    fn begin_type3_glyph(&mut self, font: u64) {
        let nested = FontSource::type3_scope(&*self.scope, font);
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
    }

    fn end_type3_glyph(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }
}

/// 12.5.5: an appearance names images in its own `/Resources`, the scope
/// `annots::draw` hands over before it runs the appearance and takes back
/// after; and each annotation it reaches, drawn or hidden, is told first, so
/// every image after it is drawn by that annotation.
impl AppearanceDevice for Collector {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.outer
            .push(Some(std::mem::replace(&mut self.scope, scope)));
    }

    fn pop_scope(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    fn annotation(&mut self, index: usize, _widget: bool) {
        self.base = ImagePath::Annotation { index };
    }
}

impl Page {
    /// The images this page draws, in the order it first draws them, each
    /// with its samples as decoded and the colour space they are in.
    ///
    /// An image XObject drawn several times is listed once with every
    /// placement — once for each space it is drawn in, where a scope puts a
    /// default space in for it and another does not; each inline image is its
    /// own entry. Images inside form XObjects are included, found through the
    /// form's own resources, and so are those a tiling pattern's cell or a
    /// soft mask's group draws, and after the content, those the normal
    /// appearance of each annotation draws where [`Page::render`] draws it
    /// with the default options, each placement's [`ImagePath`] saying which.
    /// An image the content and an appearance both draw is one entry with
    /// both placements. See [`PageImage`] for what the samples are and are
    /// not.
    ///
    /// An image the page's configuration hides — an `/OC` it is drawn under,
    /// or its own — is listed like any other: the list is of what the page's
    /// content draws, not of what a viewer shows.
    #[must_use]
    pub fn images(&self) -> Vec<PageImage> {
        self.images_in(None)
    }

    /// [`Page::images`], counting: the page's images, and what extracting
    /// them did ([`Stats`]) — an image decoder run for each entry listed and
    /// for each inline image, the font dictionaries the page's scope
    /// resolved, and each form's scope asked for.
    ///
    /// A counted sibling, because [`Page::images`] takes nothing to ask
    /// with. The list is the one [`Page::images`] returns, to the byte.
    #[must_use]
    pub fn images_counted(&self) -> (Vec<PageImage>, Stats) {
        let work = Arc::new(crate::stats::begin());
        let images = self.images_in(Some(&work));
        (images, work.stats())
    }

    /// The images this page draws, counting into `work` when the operation
    /// is counting.
    fn images_in(&self, work: Option<&Arc<Work>>) -> Vec<PageImage> {
        let content = crate::stats::content(&self.doc, &self.inner, work);
        // One operation, whose every scope reads a stream once: a form's
        // content however often it is drawn, a profile two images share.
        let resources = Arc::new(PageResources::new_in(
            &self.doc,
            &self.inner,
            None,
            Operation::new(work.cloned()),
        ));
        let mut collector = Collector {
            scope: Arc::clone(&resources),
            outer: Vec::new(),
            images: Vec::new(),
            listed: BTreeMap::new(),
            walked: Vec::new(),
            paths: Vec::new(),
            base: ImagePath::Content,
        };
        interpret(&content, Matrix::IDENTITY, &mut collector, &*resources);
        // After the content, as a render draws the annotations over it: each
        // appearance prepared and placed as a render at magnification 1 with
        // the default options prepares and places it, in the same operation.
        annots::draw(
            &self.doc,
            &self.inner,
            None,
            &mut collector,
            resources.operation(),
            annots::Placement::new(1.0, self.inner.rotation),
            annots::Kinds::ALL,
        );
        collector.images
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document of `objects`, numbered from one, the first its catalog.
    fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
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

    /// A stream object of `entries` holding `data`.
    fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream");
        out
    }

    /// **A cell painted a thousand times is walked once** (FT-28.1): a page
    /// that fills a thousand rectangles with one tiling pattern, whose cell
    /// draws an image named in the pattern's own `/Resources`, walks the
    /// cell once and lists the image once, with one placement — the origin
    /// cell's, its `/Matrix` onto the page's default space — drawn by that
    /// pattern at its steps.
    #[test]
    fn a_cell_painted_a_thousand_times_is_walked_once() {
        let content: String = std::iter::once("/Pattern cs /P0 scn\n".to_owned())
            .chain((0..1000).map(|k| format!("{} {} 1 1 re f\n", k % 40, k / 40)))
            .collect();
        let bytes = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Resources << /Pattern << /P0 5 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
            stream("", content.as_bytes()),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 12 /Matrix [2 0 0 2 5 7] \
                 /Resources << /XObject << /Im0 6 0 R >> >>",
                b"q 10 0 0 10 0 0 cm /Im0 Do Q",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8",
                &[0x80],
            ),
        ]);
        let doc = crate::Document::open(bytes).expect("it opens");
        let page = doc.page(0).expect("a page");
        CELL_WALKS.with(|walks| walks.set(0));
        let images = page.images();
        assert_eq!(CELL_WALKS.with(std::cell::Cell::get), 1, "walked once");
        assert_eq!(images.len(), 1);
        let image = &images[0];
        assert_eq!(image.placements, [[20.0, 0.0, 0.0, 20.0, 5.0, 7.0]]);
        assert_eq!(
            image.paths,
            [ImagePath::TilingCell {
                pattern: ObjRef { num: 5, gen: 0 },
                xstep: 10.0,
                ystep: 12.0,
            }]
        );
    }

    /// **A cell with no `/Resources` names its image in the painting scope**
    /// (FT-28.1, 8.7.3.2): a pattern that brings none, painted by the page,
    /// draws the image the page's `/XObject` names; selected and never
    /// painted, it draws nothing and lists nothing; and a cell that paints
    /// with its own pattern is walked once.
    #[test]
    fn a_cell_with_no_resources_names_its_image_in_the_painting_scope() {
        let document = |content: &[u8]| {
            pdf(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
                  /Resources << /Pattern << /P0 5 0 R >> /XObject << /Im0 6 0 R >> >> \
                  /Contents 4 0 R >>"
                    .to_vec(),
                stream("", content),
                stream(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
                     /BBox [0 0 10 10] /XStep 10 /YStep 10",
                    b"/Pattern cs /P0 scn 0 0 10 10 re f q 5 0 0 5 1 2 cm /Im0 Do Q",
                ),
                stream(
                    "/Type /XObject /Subtype /Image /Width 1 /Height 1 \
                     /ColorSpace /DeviceGray /BitsPerComponent 8",
                    &[0x40],
                ),
            ])
        };
        let painted = crate::Document::open(document(b"/Pattern cs /P0 scn 0 0 50 50 re f"))
            .expect("it opens");
        CELL_WALKS.with(|walks| walks.set(0));
        let images = painted.page(0).expect("a page").images();
        assert_eq!(
            CELL_WALKS.with(std::cell::Cell::get),
            1,
            "its own paint walks nothing"
        );
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].name, b"Im0");
        assert_eq!(images[0].placements, [[5.0, 0.0, 0.0, 5.0, 1.0, 2.0]]);
        assert!(matches!(
            images[0].paths.as_slice(),
            [ImagePath::TilingCell { pattern, .. }] if *pattern == ObjRef { num: 5, gen: 0 }
        ));

        let selected = crate::Document::open(document(b"/Pattern cs /P0 scn")).expect("it opens");
        assert!(selected.page(0).expect("a page").images().is_empty());
    }

    /// **A mask's group places its image each time a `gs` runs it**
    /// (FT-28.2): a page that sets one soft mask at two transforms, and a
    /// tiling cell it paints with that sets it again, lists the group's image
    /// once with three placements — each the group's `cm` at the CTM of the
    /// `gs` that ran it, the cell's at the cell's origin — each drawn by the
    /// group, the innermost of what was running.
    #[test]
    fn a_mask_group_places_its_image_each_time_a_gs_runs_it() {
        let bytes = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] \
              /Resources << /ExtGState << /GS0 5 0 R >> /Pattern << /P0 7 0 R >> >> \
              /Contents 4 0 R >>"
                .to_vec(),
            stream(
                "",
                b"q 1 0 0 1 10 0 cm /GS0 gs Q q 1 0 0 1 20 0 cm /GS0 gs Q \
                  /Pattern cs /P0 scn 0 0 50 50 re f",
            ),
            b"<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 6 0 R >> >>".to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                 /Group << /S /Transparency /CS /DeviceGray >> \
                 /Resources << /XObject << /Im0 8 0 R >> >>",
                b"q 2 0 0 2 0 0 cm /Im0 Do Q",
            ),
            stream(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
                 /XStep 10 /YStep 10 /Matrix [1 0 0 1 3 4] \
                 /Resources << /ExtGState << /GS0 5 0 R >> >>",
                b"/GS0 gs",
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8",
                &[0x60],
            ),
        ]);
        let doc = crate::Document::open(bytes).expect("it opens");
        let images = doc.page(0).expect("a page").images();
        assert_eq!(images.len(), 1, "{images:#?}");
        assert_eq!(
            images[0].placements,
            [
                [2.0, 0.0, 0.0, 2.0, 10.0, 0.0],
                [2.0, 0.0, 0.0, 2.0, 20.0, 0.0],
                [2.0, 0.0, 0.0, 2.0, 3.0, 4.0],
            ]
        );
        let group = ImagePath::SoftMask {
            group: ObjRef { num: 6, gen: 0 },
        };
        assert_eq!(images[0].paths, [group, group, group]);
    }
}
