//! A 3D annotation's artwork drawn where the annotation is (ISO 32000-1 13.6.2
//! and 13.6.4, `docs/design/3d.md`, "On a page").
//!
//! The artwork is drawn as an image of a document's is: an image named in a scope
//! of its own, with a sample on each pixel, whose samples are worked out for the
//! part of it a render has ([`Picture`]). So whatever is done to a page's images is
//! done to it, and a tile of the page is the same as there.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tinker_pdf_content::{
    interpret, BlendMode, Device, GraphicsState, Group, ImageRef, Matrix, PathSegment,
};
use tinker_pdf_cos::{pages as cos_pages, CosDocument, Dict, Name, ObjRef, Object, Rect, Resolve};
use tinker_pdf_crypto::md5::md5;
use tinker_pdf_math::{tan, to_radians};
use tinker_pdf_pool::Executor;
use tinker_pdf_raster::image::SourceWindow;
use tinker_pdf_render::{CancelToken, PixelFrame, RenderWarning};

use super::scene::{self, Budget, Content, NodeOverride, Refused, Scene, Shot, Staged, Viewpoint};
use super::{
    read, scene_of, ActivatedBy, Artwork, ArtworkError, ArtworkFormat, BoxSide, Camera, Clipping,
    ConeWidth, InitialView, Lens, LightingScheme, NodeName, RenderMode, RenderStyle, View,
};
use crate::annotations::AnnotationFlags;
use crate::annots::{blend_of, AppearanceDevice, Placement};
use crate::copies::{followed, value, Copies};
use crate::fonts::Faces;
use crate::measure::name_of;
use crate::resources::{Operation, PageResources};
use crate::ArtworkLimits;

/// Whether a render draws the artwork of a 3D annotation or the annotation's
/// normal appearance (13.6.2).
///
/// Either stands where the other cannot: the normal appearance where the artwork
/// cannot be drawn, and the artwork where the annotation has no normal appearance,
/// which it should have, and that render asks for one.
///
/// A page printed as it is meant to be printed, with the picture that stands for its artwork:
///
/// ```
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
/// # 4 0 obj << /Type /Annot /Subtype /3D /F 4 /Rect [20 20 80 80] /3DD 5 0 R /3DA << /A /PO >>
/// #   /AP << /N 6 0 R >> >> endobj
/// # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 >> stream
/// #
/// # endstream endobj
/// # 6 0 obj << /Type /XObject /Subtype /Form /BBox [0 0 60 60] /Length 27 >> stream
/// # 0.2 0.3 0.6 rg 0 0 60 60 re f
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let page = tinker_pdf::Document::open(&file[..])?.page(0).ok_or("no page")?;
/// use tinker_pdf::three_d::ArtworkRendering;
/// use tinker_pdf::RenderOptions;
///
/// let printed = RenderOptions { artwork: ArtworkRendering::Never, ..RenderOptions::default() };
/// let picture = page.render(&printed);
/// assert_eq!(picture.data[(50 * 200 + 50) * 3..][..3], [51, 77, 153], "its middle");
/// assert!(picture.warnings.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ArtworkRendering {
    /// The artwork of an annotation that is to be active, in its place on the
    /// page, as soon as the page is open or can be seen, and the normal appearance
    /// of any other: what a reader shows that nobody works with (Table 299,
    /// NOTE 2).
    #[default]
    Activated,
    /// The artwork, whenever the annotation is to be active.
    Always,
    /// The normal appearance, and nothing where there is none.
    Never,
}

/// What the normal appearance of an annotation can draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Normal {
    /// Nothing: there is none, or none that can be drawn.
    Missing,
    /// What is within the annotation's rectangle.
    Within,
    /// Anything: it has no box.
    Anywhere,
}

/// Reads the artworks of a page's annotations.
pub(crate) struct Artworks<'a> {
    page: ObjRef,
    /// The page's `/Annots`.
    pub(crate) entries: &'a [Object],
    /// The page's `/Resources`.
    pub(crate) resources: Option<Arc<Dict>>,
    copies: Copies,
    /// How many of the page's annotations are 3D annotations.
    count: u64,
    /// The first place there of each of those that is an object of its own.
    places: BTreeMap<ObjRef, usize>,
    /// The page's colour spaces, as resources: what an image of its own is in
    /// goes by them.
    spaces: Arc<Dict>,
    /// What has been read, by its place.
    read: BTreeMap<usize, Option<Arc<OnPage>>>,
    /// The first of the 3D annotations with each name (`/NM`), once a markup says
    /// one.
    names: Option<BTreeMap<String, usize>>,
    /// What reading names may still take.
    letters: Copies,
}

impl<'a> Artworks<'a> {
    /// A reader for the page whose `/Annots` has these entries.
    pub(crate) fn of(
        doc: &CosDocument,
        page: &cos_pages::Page,
        entries: &'a [Object],
    ) -> Artworks<'a> {
        let (mut count, mut places) = (0, BTreeMap::new());
        for (at, entry) in entries.iter().enumerate() {
            let mut held = None;
            let dict = followed(doc, entry, &mut held).as_dict();
            if dict.is_some_and(|dict| is_3d(doc, dict)) {
                count += 1;
                if let Some(artwork) = doc.object_named(entry) {
                    places.entry(artwork).or_insert(at);
                }
            }
        }
        let key = doc.intern(b"ColorSpace");
        let resources = page.resources.as_ref();
        let stated = resources.and_then(|resources| resources.get(key));
        let held = crate::limits::of(doc);
        Artworks {
            page: page.reference,
            entries,
            resources: page.resources.clone(),
            copies: Copies::new(held.artwork.max_artwork_bytes),
            count,
            places,
            spaces: Arc::new(
                stated
                    .map(|spaces| (key, spaces.clone()))
                    .into_iter()
                    .collect(),
            ),
            read: BTreeMap::new(),
            names: None,
            letters: Copies::new(held.reading.max_annotation_bytes),
        }
    }

    /// What [`Self::read`] had of the annotation at a place, where it was asked.
    pub(crate) fn known(&self, index: usize) -> Option<Option<Arc<OnPage>>> {
        self.read.get(&index).cloned()
    }

    /// The artwork of the annotation at a place in `/Annots`, or `None` where that
    /// is no 3D annotation.
    pub(crate) fn read(
        &mut self,
        doc: &CosDocument,
        index: usize,
        dict: &Dict,
        place: (Rect, AnnotationFlags),
        normal: Normal,
    ) -> Option<Arc<OnPage>> {
        let read = self.read_anew(doc, index, dict, place, normal);
        let read = read.map(Arc::new);
        self.read.insert(index, read.clone());
        read
    }

    fn read_anew(
        &mut self,
        doc: &CosDocument,
        index: usize,
        dict: &Dict,
        (rect, flags): (Rect, AnnotationFlags),
        normal: Normal,
    ) -> Option<OnPage> {
        let mut artwork = read(doc, None, dict, &mut self.copies)?;
        let view = match std::mem::replace(&mut artwork.initial, InitialView::Artwork) {
            InitialView::Listed(at) if at < artwork.views.len() => {
                Some(artwork.views.swap_remove(at))
            }
            InitialView::Own(view) => Some(*view),
            InitialView::Listed(_) | InitialView::Artwork => None,
        };
        Some(OnPage {
            page: self.page,
            index,
            active: is_active(&artwork),
            stream: artwork.stream,
            format: artwork.format,
            view,
            view_box: artwork.view_box,
            unread: artwork.incomplete,
            rect,
            no_zoom: flags.no_zoom(),
            no_rotate: flags.no_rotate(),
            blend: blend_of(doc, dict),
            normal,
            count: self.count.max(1),
            spaces: Arc::clone(&self.spaces),
            digests: OnceLock::new(),
            kept: Mutex::new(None),
        })
    }

    /// What a markup annotation is made for, which is a view of a 3D annotation
    /// ([`tinker_pdf_cos::marks_a_view`]).
    pub(crate) fn made_for(&mut self, doc: &CosDocument, markup: &Dict) -> Option<MadeFor> {
        let mut held = None;
        let made_for = value(doc, markup, b"ExData", &mut held)?.as_dict()?;
        let annotation = match self.letters.text(doc, made_for, b"3DA") {
            Some(name) => self.names(doc).get(&name).copied(),
            None => {
                let named = made_for.get(doc.intern(b"3DA"));
                let named = named.and_then(|named| doc.object_named(named));
                named.and_then(|named| self.places.get(&named).copied())
            }
        };
        let mut held = None;
        let digest = value(doc, made_for, b"MD5", &mut held).and_then(Object::as_string);
        Some(MadeFor {
            annotation,
            view: made_for.get_ref(doc.intern(b"3DV")),
            digest: digest.and_then(|digest| digest.bytes.as_slice().try_into().ok()),
        })
    }

    /// The first of the page's 3D annotations with each name.
    fn names(&mut self, doc: &CosDocument) -> &BTreeMap<String, usize> {
        let (entries, letters) = (self.entries, &mut self.letters);
        self.names.get_or_insert_with(|| {
            let mut names = BTreeMap::new();
            for (at, entry) in entries.iter().enumerate() {
                let mut held = None;
                let dict = followed(doc, entry, &mut held).as_dict();
                let dict = dict.filter(|dict| is_3d(doc, dict));
                if let Some(name) = dict.and_then(|dict| letters.text(doc, dict, b"NM")) {
                    names.entry(name).or_insert(at);
                }
            }
            names
        })
    }
}

/// What a markup annotation says it is made for: a view of a 3D annotation (13.6.6,
/// Table 313).
pub(crate) struct MadeFor {
    /// The place of the 3D annotation in `/Annots`, or `None` where the page has
    /// no such annotation.
    pub(crate) annotation: Option<usize>,
    /// The view, or `None` where it is no object of its own, and so nobody else's.
    view: Option<ObjRef>,
    /// The checksum of the artwork it is made for, where it says that (`/MD5`).
    digest: Option<Digest>,
}

impl MadeFor {
    /// The markup as it is drawn with its 3D annotation, or `None` where that opens
    /// with another view: one that says the same is another all the same (13.6.6,
    /// NOTE). All that it draws is `within` a rectangle, which its flags may move
    /// ([`Placement`]), or may be anywhere.
    pub(crate) fn on(
        self,
        artwork: Arc<OnPage>,
        within: Option<(Rect, AnnotationFlags)>,
    ) -> Option<Markup> {
        let opens_with = artwork.view.as_ref().and_then(|view| view.reference);
        let is_it = opens_with.is_some() && opens_with == self.view;
        is_it.then_some(Markup {
            on: artwork,
            digest: self.digest,
            within,
        })
    }
}

/// A markup annotation made for the view that its 3D annotation opens with.
pub(crate) struct Markup {
    on: Arc<OnPage>,
    digest: Option<Digest>,
    within: Option<(Rect, AnnotationFlags)>,
}

impl Markup {
    /// Whether a render that asks for this has the artwork drawn, if it can be, and
    /// with it the markup.
    pub(crate) fn is_wanted(&self, asked: ArtworkRendering) -> bool {
        self.on.is_wanted(asked)
    }

    /// Whether a render draws the markup, which is at this place in `/Annots`: only
    /// if it draws the artwork too, on whatever part of the page. It is told where
    /// that artwork is not the one the markup is made for.
    pub(crate) fn is_seen(
        &self,
        index: usize,
        sitting: &mut Sitting<'_>,
        device: &mut impl AppearanceDevice,
    ) -> bool {
        let Some(frame) = device.pixels() else {
            return false;
        };
        let is_apart = self.within.is_some_and(|(rect, flags)| {
            let placement = sitting.placement;
            let (x0, y0, x1, y1) = placement.placed(rect, flags.no_zoom(), flags.no_rotate());
            let round = frame.pixels_round(&[(x0, y0), (x1, y1)]);
            !round.is_some_and(|pixels| frame.draws(pixels))
        });
        // Then nothing comes of drawing it, and there is nothing to find out.
        if is_apart || frame.cancel.is_cancelled() {
            return true;
        }
        if !self.on.is_shown(&frame, sitting) {
            return false;
        }
        let digests = self.digest.map(|_| self.on.digests(sitting));
        if digests.is_some_and(|digests| !digests.contains(&self.digest)) {
            device.report(RenderWarning::ChangedArtwork { annotation: index });
        }
        true
    }
}

/// A checksum of a 3D stream's data (Table 313, `/MD5`).
type Digest = [u8; 16];

/// Whether an annotation's dictionary is a 3D annotation's.
pub(crate) fn is_3d(doc: &CosDocument, annotation: &Dict) -> bool {
    name_of(doc, annotation, b"Subtype").as_deref() == Some(b"3D")
}

/// Whether an artwork is shown on its page as soon as that is open or can be seen,
/// and not in a window of its own or when somebody asks for it.
fn is_active(artwork: &Artwork) -> bool {
    let activation = &artwork.activation;
    let at_once = match activation.activated {
        ActivatedBy::PageOpened | ActivatedBy::PageSeen => true,
        ActivatedBy::Request => false,
    };
    at_once && activation.window.is_none()
}

/// What one picture of an artwork is told from another by: the annotation, by its
/// page and its place there, and the pixels. Everything else is the document's to
/// say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ArtworkKey {
    page: ObjRef,
    index: usize,
    size: [u32; 2],
    /// The bits of [`Shot::to_pixels`].
    to_pixels: [u64; 6],
}

/// An artwork made ready to be drawn, or why it cannot be: the reason
/// [`RenderWarning::UndrawnArtwork`] gives.
pub(crate) type Ready = Result<Arc<Staged>, &'static str>;

/// What one render has read and found out of the artworks of its page.
#[derive(Default)]
pub(crate) struct Scenes {
    /// The scenes, by the streams they are in.
    read: BTreeMap<ObjRef, Result<Arc<Scene<'static>>, &'static str>>,
    /// The checksums of those streams' data ([`OnPage::digests`]).
    digests: BTreeMap<ObjRef, [Option<Digest>; 2]>,
    /// Whether an annotation's artwork can be drawn, by its place in `/Annots`.
    shown: BTreeMap<usize, bool>,
}

/// What a render draws the artworks of a page with.
pub(crate) struct Sitting<'r> {
    pub(crate) doc: &'r Arc<CosDocument>,
    pub(crate) provider: Option<&'r Arc<Faces>>,
    pub(crate) op: &'r Operation,
    pub(crate) placement: Placement,
    pub(crate) asked: ArtworkRendering,
    pub(crate) scenes: &'r mut Scenes,
}

/// A 3D annotation's artwork, and where the annotation is on its page.
pub(crate) struct OnPage {
    page: ObjRef,
    /// The annotation's place in `/Annots`.
    index: usize,
    /// [`is_active`].
    active: bool,
    stream: Option<ObjRef>,
    format: Option<ArtworkFormat>,
    /// The view it is shown from, or `None` for the artwork's own.
    view: Option<View>,
    view_box: [f64; 4],
    /// [`Artwork::incomplete`].
    unread: bool,
    rect: Rect,
    no_zoom: bool,
    no_rotate: bool,
    /// The blend mode the annotation is painted in (ISO 32000-2 12.5.5).
    blend: BlendMode,
    normal: Normal,
    /// How many 3D annotations its page has.
    count: u64,
    spaces: Arc<Dict>,
    /// The checksums of the stream's data, once a markup says one.
    digests: OnceLock<[Option<Digest>; 2]>,
    /// The last picture made ready of it, where there is no cache of the
    /// document's to have it: for the next tile of a page that is retained.
    kept: Mutex<Option<(ArtworkKey, Ready)>>,
}

/// Where the parts of an annotation are in one render.
struct Places {
    /// Takes a place of the annotation's, in default user space, to where 12.5.3's
    /// flags have it there.
    moved: Matrix,
    /// The middle of the 3D view box, and how wide and high that is, before
    /// they do.
    middle: (f64, f64),
    side: [f64; 2],
    /// The corners of what there is of the box within the annotation's rectangle,
    /// and those of the rectangle, after they do.
    shown: [(f64, f64); 4],
    all: [(f64, f64); 4],
}

impl OnPage {
    /// Whether a render that asks for this has the artwork drawn, if it can be,
    /// and not the normal appearance.
    pub(crate) fn is_wanted(&self, asked: ArtworkRendering) -> bool {
        match asked {
            ArtworkRendering::Activated => self.active || self.normal == Normal::Missing,
            ArtworkRendering::Always => true,
            ArtworkRendering::Never => false,
        }
    }

    /// Draws the artwork on `device`, and says whether that is what the annotation
    /// has there: where it is not, its normal appearance is to be drawn.
    pub(crate) fn draw(
        &self,
        sitting: &mut Sitting<'_>,
        device: &mut impl AppearanceDevice,
    ) -> bool {
        if !self.is_wanted(sitting.asked) {
            return false;
        }
        let Some(frame) = device.pixels() else {
            return false;
        };
        if frame.cancel.is_cancelled() {
            return true;
        }
        let places = self.places(sitting.placement);
        // Which of the two there is needs the artwork to be made ready, and makes
        // no difference to a part of the page that neither of them is on.
        let round = frame.pixels_round(&places.all);
        let apart = !round.is_some_and(|pixels| frame.draws(pixels));
        if apart && self.normal != Normal::Anywhere {
            return true;
        }
        let pixels = frame.pixels_round(&places.shown);
        let ready = self.ready(&frame, &places, pixels, sitting);
        sitting.scenes.shown.insert(self.index, ready.is_ok());
        let ready = match ready {
            Ok(ready) => ready,
            Err(reason) => {
                device.report(RenderWarning::UndrawnArtwork {
                    annotation: self.index,
                    reason: reason.to_string(),
                });
                return false;
            }
        };

        let background = self.view.as_ref().map(|view| view.background);
        let ground = background.map_or(super::WHITE, |background| background.colour);
        let whole = background.is_some_and(|background| background.whole);
        let round = round.filter(|_| whole);
        let mut lacks = Vec::new();
        if let Some(staged) = &ready {
            lacks.extend((!staged.lost.is_empty()).then_some("LostModel"));
            lacks.extend((!staged.bare.is_empty()).then_some("BareTexture"));
            lacks.extend(staged.cut.then_some("TooManyPlaces"));
        }
        let picture = ready.map_or(Pixels::Flat(ground), Pixels::Of);
        let picture = Arc::new(Picture::new(picture, &frame.cancel));
        self.as_one(device, |device, blend| {
            if let Some(round) = round {
                let flat = Arc::new(Picture::new(Pixels::Flat(ground), &frame.cancel));
                let placed = frame.image_on(round);
                self.lay(flat, placed, &places.all, blend, sitting, device);
            }
            if let Some(pixels) = pixels {
                let (picture, placed) = (Arc::clone(&picture), frame.image_on(pixels));
                self.lay(picture, placed, &places.shown, blend, sitting, device);
                self.overlay(&places, sitting, device);
            }
        });
        lacks.extend(picture.is_crowded().then_some("CrowdedPixel"));
        let view = self.view.as_ref();
        let lens = view.map(|view| (view.overlay, view.projection.lens));
        if let Some((Some(_), Lens::Perspective { .. })) = lens {
            lacks.push("PerspectiveOverlay");
        }
        lacks.extend(self.unread.then_some("UnreadView"));
        for reason in lacks {
            device.report(RenderWarning::IncompleteArtwork {
                annotation: self.index,
                reason: reason.to_string(),
            });
        }
        true
    }

    /// Whether [`Self::draw`] draws the artwork in a render of any part of the page
    /// that has it on it.
    fn is_shown(&self, frame: &PixelFrame, sitting: &mut Sitting<'_>) -> bool {
        if !self.is_wanted(sitting.asked) {
            return false;
        }
        if let Some(shown) = sitting.scenes.shown.get(&self.index) {
            return *shown;
        }
        let places = self.places(sitting.placement);
        let pixels = frame.pixels_round(&places.shown);
        let shown = self.ready(frame, &places, pixels, sitting).is_ok();
        sitting.scenes.shown.insert(self.index, shown);
        shown
    }

    /// The checksums of the stream's data as they are in the file, and decoded:
    /// 13.6.6 does not say which of the two is meant.
    fn digests(&self, sitting: &mut Sitting<'_>) -> [Option<Digest>; 2] {
        if let Some(kept) = self.digests.get() {
            return *kept;
        }
        let Some(stream) = self.stream else {
            return [None; 2];
        };
        let (doc, work) = (sitting.doc, sitting.op.work().map(|work| &**work));
        let of = |data: Vec<u8>| md5(&data);
        let digests = *sitting.scenes.digests.entry(stream).or_insert_with(|| {
            let stored = doc.stream_raw(stream).ok().map(of);
            let decoded = doc.stream_decoded_counted(stream, work).ok();
            [stored, decoded.map(of)]
        });
        if sitting.op.may_keep() {
            // Another render that came to them first has the same.
            let _ = self.digests.set(digests);
        }
        digests
    }

    /// The rectangle the annotation is drawn within, as an axis-aligned box in
    /// default user space.
    pub(crate) fn placed_rect(&self, placement: Placement) -> (f64, f64, f64, f64) {
        placement.placed(self.rect, self.no_zoom, self.no_rotate)
    }

    fn places(&self, placement: Placement) -> Places {
        let moved = placement.matrix(self.rect, self.no_zoom, self.no_rotate);
        let moved = moved.unwrap_or(Matrix::IDENTITY);
        let Rect { x0, y0, x1, y1 } = self.rect;
        let all = [x0, y0, x1, y1];
        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let [left, lower, right, upper] = self.view_box;
        let stated = [x + left, y + lower, x + right, y + upper];
        // A box that nothing of the annotation is in is none, and all of the
        // rectangle is what stands for that.
        let cut = [
            stated[0].max(x0),
            stated[1].max(y0),
            stated[2].min(x1),
            stated[3].min(y1),
        ];
        let is_box = cut[0] < cut[2] && cut[1] < cut[3];
        let (stated, shown) = if is_box { (stated, cut) } else { (all, all) };
        let corners = |[x0, y0, x1, y1]: [f64; 4]| {
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| moved.apply(x, y))
        };
        let [x0, y0, x1, y1] = stated;
        Places {
            moved,
            middle: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            side: [x1 - x0, y1 - y0],
            shown: corners(shown),
            all: corners(all),
        }
    }

    /// The artwork made ready to be drawn in these pixels of the page, or `None`
    /// where the render only marks where an image is.
    fn ready(
        &self,
        frame: &PixelFrame,
        places: &Places,
        pixels: Option<[u32; 4]>,
        sitting: &mut Sitting<'_>,
    ) -> Result<Option<Arc<Staged>>, &'static str> {
        if !frame.decodes_images {
            // What is in the stream is not looked at.
            return match (&self.format, self.stream) {
                (None | Some(ArtworkFormat::U3d), Some(_)) => Ok(None),
                (None | Some(ArtworkFormat::U3d), None) => Err(reason(&ArtworkError::NoStream)),
                (Some(format), _) => Err(reason(&ArtworkError::Format(format.clone()))),
            };
        }
        let [left, upper, right, lower] = pixels.unwrap_or_default();
        // From the picture's plane, whose middle is the box's, to its own pixels.
        let to_page = Matrix::translate(places.middle.0, places.middle.1).then(&places.moved);
        let to_own = Matrix::translate(-f64::from(left), -f64::from(upper));
        let Matrix { a, b, c, d, e, f } = to_page.then(&frame.to_pixels).then(&to_own);
        let key = ArtworkKey {
            page: self.page,
            index: self.index,
            size: [right - left, lower - upper],
            to_pixels: [a, b, c, d, e, f].map(f64::to_bits),
        };

        let op = sitting.op;
        if let Some(cache) = op.cache() {
            let (ready, _) = cache.artwork(key, op.work().map(|work| &**work), || {
                let made = self.staged(&key, places.side, sitting);
                let bytes = made.as_ref().map_or(0, |staged| staged.bytes());
                op.fill(made, bytes)
            });
            return ready.map(Some);
        }
        if op.keeps_nothing() {
            return self.staged(&key, places.side, sitting).map(Some);
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, ready)) = kept.as_ref().filter(|(of, _)| *of == key) {
            return ready.clone().map(Some);
        }
        // What was kept goes before there is another. All of a page's are held to
        // what one may be.
        *kept = None;
        let made = self.staged(&key, places.side, sitting);
        let bytes = made.as_ref().map_or(0, |staged| staged.bytes());
        let held = &crate::limits::of(sitting.doc).artwork;
        if op.may_keep() && bytes <= held.max_decoded_bytes / self.count {
            *kept = Some((key, made.clone()));
        }
        made.map(Some)
    }

    fn staged(&self, key: &ArtworkKey, side: [f64; 2], sitting: &mut Sitting<'_>) -> Ready {
        let stream = self.stream.ok_or(reason(&ArtworkError::NoStream))?;
        let held = &crate::limits::of(sitting.doc).artwork;
        let scene = sitting.scenes.read.entry(stream).or_insert_with(|| {
            let work = sitting.op.work().map(|work| &**work);
            let decoded = |stream| sitting.doc.stream_decoded_counted(stream, work).ok();
            let scene = scene_of(self.format.as_ref(), Some(stream), held, decoded);
            scene.map(Arc::new).map_err(|error| reason(&error))
        });
        let scene = scene.clone()?;
        let shot = self.shot(&scene, key, side);
        let staged = scene.stage(&shot, &mut budget(self.count, held));
        staged.map(Arc::new).map_err(|refused| match refused {
            Refused::TooLarge => "TooLarge",
            Refused::TooLong => "TooLong",
            // Nothing else is said of a whole picture.
            _ => "NotAScene",
        })
    }

    /// What is to be drawn of the scene, on a 3D view box so wide and high.
    fn shot(&self, scene: &Scene<'_>, key: &ArtworkKey, side: [f64; 2]) -> Shot {
        let view = self.view.as_ref();
        let stated = view.into_iter().flat_map(|view| &view.nodes);
        let nodes: Vec<NodeOverride> = stated
            .filter_map(|stated| {
                let mut node = NodeOverride::new(stated.node.find(&scene.nodes)?);
                (node.visible, node.opacity) = (stated.visible, stated.opacity);
                (node.matrix, node.mode) = (stated.matrix.map(square), stated.render_mode);
                Some(node)
            })
            .collect();

        // From where. A node that is not there leaves it to the artwork's own view.
        let own = |path: &[NodeName]| Own::of(scene, &nodes, path);
        let own = match view.map(|view| &view.camera) {
            Some(Camera::Matrix(_)) => None,
            Some(Camera::Node(path)) => own(path).or_else(|| own(&[])),
            Some(Camera::Artwork) | None => own(&[]),
        };
        let viewpoint = match (view.map(|view| &view.camera), &own) {
            (Some(Camera::Matrix(camera)), _) => {
                let [x, y, z, place] =
                    [0, 3, 6, 9].map(|at| [camera[at], camera[at + 1], camera[at + 2]]);
                Viewpoint::new(x, y, z, place)
            }
            (_, Some(own)) => Viewpoint::of_node(&own.to_world),
            // So that it is in the picture whole, whichever way that is longer.
            (_, None) => Viewpoint::fitting(side[0].min(side[1]) / 2.0),
        };

        let mut shot = Shot::new(key.size, viewpoint);
        shot.to_pixels = key.to_pixels.map(f64::from_bits);
        let Rect { x0, y0, x1, y1 } = self.rect;
        // The artwork's own projection counts where the document states no view:
        // one that it does state is by its own dictionary or that one's defaults.
        let taken = match (view, &own) {
            (None, Some(own)) => own.projected(side[1]),
            _ => {
                let stated = view.map_or(super::Projection::DEFAULT, |view| view.projection);
                projected(&stated, side, [x1 - x0, y1 - y0])
            }
        };
        (shot.perspective, shot.scale) = (taken.perspective, taken.scale);
        (shot.near, shot.far) = (taken.near, taken.far);
        shot.view = own.map(|own| own.view.clone());
        shot.background = view.map_or(super::WHITE, |view| view.background.colour);
        let mode = view.and_then(|view| view.render_mode);
        shot.mode = mode.unwrap_or(RenderMode::new(RenderStyle::Solid));
        let lighting = view.and_then(|view| view.lighting);
        shot.lighting = match lighting.unwrap_or(LightingScheme::Artwork) {
            LightingScheme::Artwork if !is_lit(scene) => LightingScheme::Headlamp,
            stated => stated,
        };
        let sections = view.and_then(|view| view.cross_sections.as_deref());
        shot.sections = sections
            .unwrap_or_default()
            .iter()
            .filter_map(section)
            .collect();
        shot.nodes = nodes;
        shot
    }

    /// Runs `draw`, which draws what the annotation shows, so that this is painted as
    /// one object in the annotation's blend mode: the artwork, its background and what
    /// is over it are a transparency group (13.6.4.3), and each painted by itself in
    /// `Normal` comes to that where the mode is `Normal`. `draw` is told the mode to
    /// paint in, which is the annotation's where `device` takes no group.
    fn as_one<D: Device>(&self, device: &mut D, draw: impl FnOnce(&mut D, BlendMode)) {
        if self.blend == BlendMode::Normal {
            return draw(device, BlendMode::Normal);
        }
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.blend = self.blend;
        let grouped = device.begin_group(Group::default(), &state);
        let blend = if grouped {
            BlendMode::Normal
        } else {
            self.blend
        };
        draw(device, blend);
        if grouped {
            device.end_group();
        }
    }

    /// Lays a picture where it is `placed`, which is on the pixels of the page it has a
    /// sample for each of, or one for all of them, and as far as `corners` reach.
    fn lay(
        &self,
        picture: Arc<Picture>,
        placed: Option<Matrix>,
        corners: &[(f64, f64); 4],
        blend: BlendMode,
        sitting: &Sitting<'_>,
        device: &mut impl AppearanceDevice,
    ) {
        let Some(placed) = placed else {
            return;
        };
        let spaces = (*self.spaces).clone();
        let (doc, op) = (sitting.doc, sitting.op.clone());
        let scope = PageResources::from_dict_in(doc, spaces, sitting.provider, op);
        let image = ImageRef {
            name: b"3D".to_vec(),
            inline: false,
            inline_dict: Vec::new(),
            inline_data: Vec::new(),
        };
        let mut state = GraphicsState::new(placed);
        state.blend = blend;
        within(device, scope.showing(picture), corners, |device| {
            device.draw_image(&image, &state);
        });
    }

    /// Draws the view's `/O` over the picture: a form whose places are on the plane
    /// the camera stands in, as wide there as they are on the picture where nothing
    /// is smaller for being farther (13.6.5).
    fn overlay(&self, places: &Places, sitting: &Sitting<'_>, device: &mut impl AppearanceDevice) {
        let view = self.view.as_ref();
        let Some((form, view)) = view.and_then(|view| Some((view.overlay?, view))) else {
            return;
        };
        let Rect { x0, y0, x1, y1 } = self.rect;
        let taken = projected(&view.projection, places.side, [x1 - x0, y1 - y0]);
        let seen = taken.scale > 0.0 && taken.scale.is_finite();
        if taken.perspective || !seen {
            return;
        }
        let placed = Matrix::scale(taken.scale, taken.scale)
            .then(&Matrix::translate(places.middle.0, places.middle.1))
            .then(&places.moved);
        let scope = || overlaid(form, sitting.doc, sitting.provider, sitting.op);
        within(device, scope(), &places.shown, |device| {
            interpret(OVERLAY, placed, device, &scope());
        });
    }

    /// Opens what drawing the artwork opens and runs the view's `/O` as that does, for
    /// what they leave to whatever is drawn after it.
    pub(crate) fn rehearse(
        &self,
        doc: &Arc<CosDocument>,
        provider: Option<&Arc<Faces>>,
        op: &Operation,
        device: &mut impl Device,
    ) {
        let form = self.view.as_ref().and_then(|view| view.overlay);
        self.as_one(device, |device, _| {
            if let Some(form) = form {
                let scope = overlaid(form, doc, provider, op);
                interpret(OVERLAY, Matrix::IDENTITY, device, &scope);
            }
        });
    }
}

/// Content that draws what [`overlaid`] names.
const OVERLAY: &[u8] = b"q /O Do Q";

/// A scope that names one form.
fn overlaid(
    form: ObjRef,
    doc: &Arc<CosDocument>,
    provider: Option<&Arc<Faces>>,
    op: &Operation,
) -> PageResources {
    let forms: Dict = [(doc.intern(b"O"), Object::Ref(form))]
        .into_iter()
        .collect();
    let names = [(Name::XOBJECT, Object::Dict(forms))].into_iter().collect();
    PageResources::from_dict_in(doc, names, provider, op.clone())
}

/// What a picture of one of so many artworks on a page may cost: all of them
/// together no more than one alone, and sixteen times as much of what a page seen
/// near is allowed and of what is held, one after the other.
fn budget(count: u64, held: &ArtworkLimits) -> Budget {
    let share = |all: u64| all / count.max(1);
    let sixteenth = |all: u64| all / count.max(16) * 16;
    Budget::within(
        sixteenth(held.max_decoded_bytes),
        share(held.max_decode_steps),
        share(held.max_drawn_samples),
    )
    .free(8192 / count.max(16))
}

/// The word a warning has for why an artwork was not read.
fn reason(error: &ArtworkError) -> &'static str {
    match error {
        ArtworkError::NoStream => "NoStream",
        ArtworkError::Unreadable => "UnreadableStream",
        ArtworkError::Format(ArtworkFormat::Prc) => "Prc",
        ArtworkError::Format(_) => "UnknownFormat",
        ArtworkError::Scene(_) => "NotAScene",
    }
}

/// Draws with the names of `scope`, within a shape of four corners in default user
/// space. The scope comes first: what draws in one starts in no clip.
fn within<D: AppearanceDevice>(
    device: &mut D,
    scope: PageResources,
    [first, rest @ ..]: &[(f64, f64); 4],
    draw: impl FnOnce(&mut D),
) {
    let mut path = vec![PathSegment::MoveTo {
        x: first.0,
        y: first.1,
    }];
    path.extend(
        rest.iter()
            .map(|(x, y)| PathSegment::LineTo { x: *x, y: *y }),
    );
    path.push(PathSegment::Close);
    device.push_scope(Arc::new(scope));
    device.save_state();
    device.clip_path(&path, &GraphicsState::new(Matrix::IDENTITY), false);
    draw(device);
    device.restore_state();
    device.pop_scope();
}

/// A document's twelve numbers as a scene has a matrix.
fn square(stated: [f64; 12]) -> [f64; 16] {
    let [a, b, c, d, e, f, g, h, i, x, y, z] = stated;
    [a, b, c, 0.0, d, e, f, 0.0, g, h, i, 0.0, x, y, z, 1.0]
}

fn section(stated: &super::CrossSection) -> Option<scene::Section> {
    let mut section = scene::Section::new(stated.centre, stated.orientation)?;
    let colour = (stated.colour, stated.opacity);
    section.square = stated.shown.then_some(colour);
    section.lines = stated.outlined.then_some(stated.outline_colour);
    Some(section)
}

/// Whether an artwork has a light of its own anywhere in its world.
fn is_lit(scene: &Scene<'_>) -> bool {
    let places = scene.instances().places;
    let mut nodes = places.iter().filter_map(|place| scene.nodes.at(place.node));
    nodes.any(|(_, node)| matches!(node.content, Content::Light { .. }))
}

/// A view node of an artwork where it stands.
struct Own<'s> {
    to_world: [f64; 16],
    camera: &'s scene::Camera,
    /// What it is shown of the scene.
    view: &'s scene::View,
}

impl<'s> Own<'s> {
    /// The view node at the end of a path, or, by no path, the first of the file's
    /// that stands anywhere.
    ///
    /// The path tells which of the places it is that the node stands in. One that
    /// names no way there is by its last name alone.
    fn of(scene: &'s Scene<'_>, nodes: &[NodeOverride], path: &[NodeName]) -> Option<Own<'s>> {
        let places = scene.posed(nodes).places;
        let content = |node: usize| match &scene.nodes.at(node)?.1.content {
            Content::View { resource, camera } => Some((resource, &**camera)),
            _ => None,
        };
        let named = path.iter().map(|name| name.find(&scene.nodes));
        let named: Vec<Option<usize>> = named.collect();
        let is_way = |mut at: usize| {
            for name in named.iter().rev().skip(1) {
                match places.get(at).and_then(|place| place.parent) {
                    Some(parent) if places.get(parent).map(|place| place.node) == *name => {
                        at = parent;
                    }
                    _ => return false,
                }
            }
            true
        };
        let place = match named.last() {
            Some(last) => {
                let node = (*last)?;
                let mut at = (0..places.len()).filter(|at| places[*at].node == node);
                let first = at.clone().next();
                at.find(|at| is_way(*at)).or(first).map(|at| &places[at])
            }
            None => {
                let views = places.iter().filter(|place| content(place.node).is_some());
                views.min_by_key(|place| place.node)
            }
        };
        let place = place?;
        let (resource, camera) = content(place.node)?;
        Some(Own {
            to_world: place.to_world,
            camera,
            view: scene.views.get(resource),
        })
    }

    /// Its own projection, on a box so high: the angle it sees and the height of a
    /// picture without perspective both go up the picture. What it has with one or
    /// with two points of flight states no angle, and is seen a right angle wide.
    fn projected(&self, height: f64) -> Projected {
        let scene::Camera { near, far, .. } = *self.camera;
        let angle = |angle: f32| projected_by(height, f64::from(angle));
        let (perspective, scale) = match self.camera.projection {
            scene::Projection::Perspective { angle: stated } => (true, angle(stated)),
            scene::Projection::Orthographic { height: high } => (false, height / f64::from(high)),
            _ => (true, angle(90.0)),
        };
        Projected {
            perspective,
            scale,
            near: (near > 0.0).then_some(f64::from(near)),
            far: (far > near).then_some(f64::from(far)),
        }
    }
}

/// How a view brings an artwork onto its picture, as a [`Shot`] has it.
struct Projected {
    perspective: bool,
    scale: f64,
    near: Option<f64>,
    far: Option<f64>,
}

/// How far from the eye the plane is on which what is seen at an angle of so many
/// degrees is so wide.
fn projected_by(wide: f64, degrees: f64) -> f64 {
    wide / (2.0 * tan(to_radians(degrees / 2.0)))
}

/// A document's projection, on a 3D view box and in an annotation's rectangle so
/// wide and high.
fn projected(stated: &super::Projection, view_box: [f64; 2], rect: [f64; 2]) -> Projected {
    let of = |side: BoxSide, [width, height]: [f64; 2]| match side {
        BoxSide::Width => width,
        BoxSide::Height => height,
        BoxSide::Shorter => width.min(height),
        BoxSide::Longer => width.max(height),
    };
    let (perspective, scale) = match stated.lens {
        Lens::Perspective {
            field_of_view,
            width,
        } => {
            let wide = match width {
                ConeWidth::Units(units) => units,
                ConeWidth::Side(side) => of(side, view_box),
            };
            (true, projected_by(wide, field_of_view))
        }
        Lens::Orthographic { scale, fitted } => {
            (false, scale * fitted.map_or(1.0, |side| of(side, rect)))
        }
    };
    let (near, far) = match stated.clipping {
        Clipping::Automatic => (None, None),
        Clipping::Stated { near, far } => (near, far),
    };
    Projected {
        perspective,
        scale,
        near,
        far,
    }
}

/// An image that no document has: what a 3D annotation shows, in the pixels a
/// render has there.
pub(crate) struct Picture {
    pixels: Pixels,
    cancel: CancelToken,
    crowded: AtomicBool,
}

/// What a [`Picture`]'s samples are.
enum Pixels {
    /// One, of this colour.
    Flat([f64; 3]),
    /// An artwork's, worked out where they are asked for.
    Of(Arc<Staged>),
}

/// How many rows of a picture are drawn at once. Each such strip is one thread's,
/// and a render that is told to stop does so between two.
const STRIP: usize = 64;

impl Picture {
    fn new(pixels: Pixels, cancel: &CancelToken) -> Picture {
        Picture {
            pixels,
            cancel: cancel.clone(),
            crowded: AtomicBool::new(false),
        }
    }

    /// Whether a pixel that was asked for lacks something that is seen through.
    fn is_crowded(&self) -> bool {
        self.crowded.load(Ordering::Relaxed)
    }

    /// How many samples wide and high it is.
    pub(crate) fn size(&self) -> [u32; 2] {
        match &self.pixels {
            Pixels::Flat(_) => [1; 2],
            Pixels::Of(staged) => staged.size(),
        }
    }

    /// The samples of a part of it, row by row: red, green and blue, each a byte,
    /// or two of them with the high one first.
    pub(crate) fn samples(
        &self,
        part: SourceWindow,
        sixteen: bool,
        threads: &dyn Executor,
    ) -> Vec<u8> {
        let [width, height] = [part.width, part.height].map(|side| side as usize);
        let row = width.saturating_mul(if sixteen { 6 } else { 3 });
        let mut out = vec![0; row.saturating_mul(height)];
        let put = |pixels: &[[u16; 3]], out: &mut [u8]| {
            let parts = pixels.as_flattened().iter();
            if sixteen {
                for (part, out) in parts.zip(out.chunks_exact_mut(2)) {
                    out.copy_from_slice(&part.to_be_bytes());
                }
            } else {
                for (part, out) in parts.zip(out) {
                    // To the nearest: a byte is 257 of them.
                    *out = ((u32::from(*part) + 128) / 257) as u8;
                }
            }
        };
        let staged = match &self.pixels {
            Pixels::Flat(colour) => {
                let whole = f64::from(u16::MAX);
                let colour = colour.map(|part| (part.clamp(0.0, 1.0) * whole).round() as u16);
                put(&vec![colour; width.saturating_mul(height)], &mut out);
                return out;
            }
            Pixels::Of(staged) => staged,
        };
        if row == 0 {
            return out;
        }
        let strips: Vec<_> = out
            .chunks_mut(row.saturating_mul(STRIP))
            .map(Mutex::new)
            .collect();
        threads.run(strips.len(), &|at| {
            let Some(strip) = strips.get(at).filter(|_| !self.cancel.is_cancelled()) else {
                return;
            };
            let mut strip = strip.lock().unwrap_or_else(PoisonError::into_inner);
            let rows = strip.len() / row;
            let mut pixels = vec![[0; 3]; rows * width];
            let from = [part.x, part.y.saturating_add((at * STRIP) as u32)];
            if staged.draw(from, [part.width, rows as u32], &mut pixels) {
                self.crowded.store(true, Ordering::Relaxed);
            }
            put(&pixels, &mut strip);
        });
        drop(strips);
        out
    }
}
