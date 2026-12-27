//! 3D artwork (ISO 32000-1 13.6): what a 3D annotation shows, the views it may
//! be shown from, and the models in it.
//!
//! Design documentation: `docs/design/3d.md`. Feature documentation:
//! `docs/features/editing.md`.
//!
//! [`Page::artworks`] and [`Document::artwork`] read the dictionaries round a
//! stream of artwork into an [`Artwork`]. [`Artwork::scene`] reads the stream
//! itself into a [`scene::Scene`], whose
//! [`placed`](scene::Scene::placed) gives every model where it stands in the
//! world, its mesh decoded. A render draws an artwork on its page, in place of
//! the annotation's normal appearance, where
//! [`RenderOptions::artwork`](crate::RenderOptions::artwork) says so.
//!
//! An entry is what the file states or its table's default. One that states
//! something its table does not list is passed over: a render mode or a lighting
//! scheme nobody knows is none, a colour in another space than `/DeviceRGB` is
//! the default colour, and a camera that is not there is the artwork's own.
//!
//! Source: ISO 32000-1 13.6 with its Tables 298 to 312. What PDF 2.0 adds is read
//! as its object model has it, and where 2.0's text was corrected the correction
//! holds.
//!
//! # Reading one
//!
//! The views of an artwork as a menu has them, and from where the first of them is seen:
//!
//! ```
//! # let file = b"%PDF-1.7
//! # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
//! # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
//! # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
//! # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R /3DV 1 >> endobj
//! # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 /VA [6 0 R 7 0 R] >> stream
//! #
//! # endstream endobj
//! # 6 0 obj << /Type /3DView /XN (Bow) /MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 9] >> endobj
//! # 7 0 obj << /Type /3DView /XN (Deck) /MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 9]
//! #   /P << /Subtype /O /OS 2.5 /OB /W >> /BG << /C [0.8 0.9 1] >> >> endobj
//! # trailer << /Root 1 0 R >>
//! # ";
//! use tinker_pdf::three_d::{Artwork, Background, BoxSide, Camera, Lens, Projection, View};
//! use tinker_pdf::Document;
//!
//! let document = Document::open(&file[..])?;
//! let boat: Artwork = document.page(0).ok_or("no page")?.artworks().remove(0);
//! let names: Vec<&str> = boat.views.iter().filter_map(|view| view.name.as_deref()).collect();
//! assert_eq!(names, ["Bow", "Deck"]);
//!
//! let first: &View = boat.initial_view().ok_or("it has none ready")?;
//! let Projection { lens, .. } = &first.projection;
//! let told = match lens {
//!     Lens::Orthographic { scale, fitted: Some(BoxSide::Width) } => format!("flat, {scale} wide"),
//!     Lens::Orthographic { .. } => "flat".to_string(),
//!     _ => "as the eye has it".to_string(),
//! };
//! assert_eq!(told, "flat, 2.5 wide");
//! assert!(matches!(first.camera, Camera::Matrix(axes) if axes[9..] == [0.0, 0.0, 9.0]));
//! let Background { colour, whole, .. } = first.background;
//! assert_eq!((colour, whole), ([0.8, 0.9, 1.0], false));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! How much of an artwork a view shows that looks at it as an eye does:
//!
//! ```
//! # let file = b"%PDF-1.7
//! # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
//! # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
//! # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
//! # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R /3DV 0 >> endobj
//! # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 /VA [6 0 R] >> stream
//! #
//! # endstream endobj
//! # 6 0 obj << /Type /3DView /XN (Bow) /MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 9]
//! #   /P << /Subtype /P /FOV 60 /PS /Min /CS /XNF /N 1 /F 40 >> >> endobj
//! # trailer << /Root 1 0 R >>
//! # ";
//! # use tinker_pdf::Document;
//! use tinker_pdf::three_d::{BoxSide, Clipping, ConeWidth, Lens};
//!
//! # let document = Document::open(&file[..])?;
//! # let boat = document.page(0).ok_or("no page")?.artworks().remove(0);
//! let view = boat.initial_view().ok_or("it has none ready")?;
//! let Lens::Perspective { field_of_view, width } = view.projection.lens else {
//!     return Err("it is flat".into());
//! };
//! assert_eq!((field_of_view, width), (60.0, ConeWidth::Side(BoxSide::Shorter)));
//! let depth = match view.projection.clipping {
//!     Clipping::Stated { near: Some(near), far: Some(far) } => Some(far - near),
//!     _ => None, // The reader finds where it begins and ends.
//! };
//! assert_eq!(depth, Some(39.0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! When a program that shows a document is to begin with an artwork, and when it may forget it:
//!
//! ```
//! # let file = b"%PDF-2.0
//! # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
//! # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
//! # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
//! # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R
//! #   /3DA << /A /PV /D /PC /DIS /I /Style /Windowed /Window << /Type /RichMediaWindow
//! # /Width << /Default 320 /Max 640 /Min 160 >> /Height << /Default 200 >>
//! # /Position << /HAlign /Center /VAlign /Near >> >> >> >> endobj
//! # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 >> stream
//! #
//! # endstream endobj
//! # trailer << /Root 1 0 R >>
//! # ";
//! # use tinker_pdf::Document;
//! use tinker_pdf::three_d::{ActivatedBy, Activation, ArtworkState, DeactivatedBy};
//! use tinker_pdf::three_d::{Window, WindowPlace, WindowSize};
//!
//! # let document = Document::open(&file[..])?;
//! # let boat = document.page(0).ok_or("no page")?.artworks().remove(0);
//! let when: &Activation = &boat.activation;
//! assert_eq!(when.activated, ActivatedBy::PageSeen, "nobody has to ask for it");
//! let ends = when.deactivated == DeactivatedBy::PageClosed;
//! assert!(ends && when.inactive == ArtworkState::Instantiated, "it is kept for the next time");
//!
//! // It is shown apart from the page, in a window of its own.
//! let window: &Window = when.window.as_ref().ok_or("it is shown on the page")?;
//! let WindowSize { first, most, least, .. } = window.width;
//! assert_eq!((first.clamp(least, most), window.place[0]), (320, WindowPlace::Centre));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! How its motions are played, and what a unit of it is called:
//!
//! ```
//! # let file = b"%PDF-2.0
//! # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
//! # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
//! # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
//! # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R
//! #   /3DU << /Type /3DU /DU (m) >> >> endobj
//! # 5 0 obj << /Type /3D /Subtype /U3D /Length 0
//! #   /AN << /Type /3DAnimationStyle /Subtype /Oscillating /PC 3 /TM 0.5 >> >> stream
//! #
//! # endstream endobj
//! # trailer << /Root 1 0 R >>
//! # ";
//! # use tinker_pdf::Document;
//! use tinker_pdf::three_d::{AnimationStyle, Playing, Unit, Units};
//!
//! # let document = Document::open(&file[..])?;
//! # let boat = document.page(0).ok_or("no page")?.artworks().remove(0);
//! let told = |Playing { times, speed, .. }: &Playing| match times {
//!     Some(times) => format!("{times} times, {speed} as fast"),
//!     None => format!("without end, {speed} as fast"),
//! };
//! let told = match &boat.animation {
//!     AnimationStyle::Linear(playing) => format!("from its beginning, {}", told(playing)),
//!     AnimationStyle::Oscillating(playing) => format!("to and fro, {}", told(playing)),
//!     _ => "not at all".to_string(),
//! };
//! assert_eq!(told, "to and fro, 3 times, 0.5 as fast");
//! let units: Units = boat.units.ok_or("it states none")?;
//! let Unit { name, .. } = units.d;
//! assert_eq!(name.as_deref(), Some("m"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a view cuts an artwork open by, and which of its parts it hides:
//!
//! ```
//! # let file = b"%PDF-1.7
//! # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
//! # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
//! # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
//! # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R /3DV 0 >> endobj
//! # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 /VA [6 0 R] >> stream
//! #
//! # endstream endobj
//! # 6 0 obj << /Type /3DView /XN (Hold) /MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 9]
//! #   /SA [<< /Type /3DCrossSection /C [0 0 2] /O [null 0 0] /PO 0.25 >>]
//! #   /NA [<< /Type /3DNode /N (mast) /V false >> << /Type /3DNode /N (hull) /O 0.5 >>] >> endobj
//! # trailer << /Root 1 0 R >>
//! # ";
//! # use tinker_pdf::Document;
//! use tinker_pdf::three_d::{CrossSection, NodeName, NodeState};
//!
//! # let document = Document::open(&file[..])?;
//! # let boat = document.page(0).ok_or("no page")?.artworks().remove(0);
//! let view = boat.initial_view().ok_or("it has none ready")?;
//! let planes = view.cross_sections.as_ref().ok_or("it says nothing of any")?;
//! let plane: &CrossSection = planes.first().ok_or("it is whole")?;
//! assert_eq!((plane.centre, plane.orientation[0]), ([0.0, 0.0, 2.0], None));
//! let is_hidden = |state: &&NodeState| state.visible == Some(false);
//! let hidden: Vec<&NodeName> =
//!     view.nodes.iter().filter(is_hidden).map(|state| &state.node).collect();
//! assert_eq!(hidden.iter().map(|name| name.text()).collect::<Vec<_>>(), ["mast"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub(crate) mod on_page;
pub mod scene;
mod texture;

use std::mem::size_of;

use tinker_pdf_cos::{decode_text_string, limits, CosDocument, Dict, ObjRef, Object};

use crate::annotations::{rect_of, MAX_ANNOTS};
use crate::copies::{followed, value, Copies};
use crate::measure::{name_of, number, numbers, one_of};
use crate::{ArtworkLimits, Bitmap, BitmapSpace, Document, Page, PixelFormat};

pub use on_page::ArtworkRendering;
pub use tinker_pdf_3d::{LightingScheme, RenderMode, RenderStyle};

/// How many bytes one [`Page::artworks`] listing, or one
/// [`Document::artwork`], may copy out of the document.
///
/// `MAX_ANNOTATION_BYTES`'s reason: a stream's `/VA` is read to
/// [`limits::MAX_ARRAY_LEN`] entries, every one of which may name the same view,
/// and that view as many node dictionaries again, all of them copied once for
/// each annotation of the page that shows the stream. The listing spends one
/// budget, charged before each copy, and what it cannot pay for is left out
/// **and said to be**: [`Artwork::incomplete`].
///
/// A view, a cross-section and a node dictionary cost the size of what they are
/// read into, whether or not there is anything to read, a string its bytes
/// before decoding, and a node's name its bytes twice.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 MiB |
/// | Any other fixture here: a stream with a view for each entry its tables have | under 16 KiB (estimate, not summed) |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **64 MiB** |
///
/// The three zeros are facts about what those paths write: none of them writes
/// a 3D annotation.
///
/// What to say of an artwork that not all was read of:
///
/// ```
/// use tinker_pdf::three_d::{Artwork, MAX_ARTWORK_BYTES};
///
/// let told = |artwork: &Artwork| match artwork.incomplete {
///     true => format!("More than {} MB of views and names.", MAX_ARTWORK_BYTES >> 20),
///     false => format!("{} views.", artwork.views.len()),
/// };
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
/// # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = tinker_pdf::Document::open(&file[..])?;
/// # let boat = document.page(0).ok_or("no page")?.artworks().remove(0);
/// assert_eq!(told(&boat), "0 views.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_ARTWORK_BYTES: usize = 64 << 20;

/// What a 3D annotation shows (13.6.2 and 13.6.3).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Artwork {
    /// The annotation, or `None` for one written into `/Annots` itself.
    pub annotation: Option<ObjRef>,
    /// `/3DD`: the stream of the artwork, or `None` where the annotation names
    /// none.
    pub stream: Option<ObjRef>,
    /// The 3D reference dictionary the stream is named through. Annotations that
    /// name the same one show one instance of the artwork, so that what is done
    /// to it in one of them is seen in all (13.6.3.3).
    pub shared: Option<ObjRef>,
    /// The stream's `/Subtype`: what the artwork is written in.
    pub format: Option<ArtworkFormat>,
    /// `/3DB`: the box the artwork is drawn in, its left, lower, right and upper
    /// edges from the middle of the annotation's rectangle, in the units of the
    /// page. All of the rectangle where the annotation states none.
    pub view_box: [f64; 4],
    /// `/3DI`: whether the artwork is there for a person to turn about, and not
    /// for a script to move. It is where the annotation does not say.
    pub interactive: bool,
    /// `/3DA`: when it is brought to life and when it is put away.
    pub activation: Activation,
    /// `/VA`: the views the stream has ready, in the order a reader lists them
    /// in.
    pub views: Vec<View>,
    /// The view it is shown from at first.
    pub initial: InitialView,
    /// `/AN`: how a reader plays the motions the artwork has.
    pub animation: AnimationStyle,
    /// `/3DU` (PDF 2.0): the units the artwork is in.
    pub units: Option<Units>,
    /// `/OnInstantiate`: the stream of a script to be run when the artwork is
    /// brought to life. Nothing here runs it.
    pub script: Option<ObjRef>,
    /// Whether something the annotation or its stream states was left unread
    /// because the listing had spent [`MAX_ARTWORK_BYTES`].
    pub incomplete: bool,
}

/// What a stream of artwork is written in (Table 300's `/Subtype`).
///
/// Whether an artwork can be read here, before it is asked for:
///
/// ```
/// use tinker_pdf::three_d::ArtworkFormat;
///
/// let is_read =
///     |format: Option<&ArtworkFormat>| matches!(format, None | Some(ArtworkFormat::U3d));
/// assert!(is_read(Some(&ArtworkFormat::U3d)));
/// assert!(!is_read(Some(&ArtworkFormat::Prc)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArtworkFormat {
    /// `/U3D`: Universal 3D (ECMA-363).
    U3d,
    /// `/PRC`: Product Representation Compact (ISO 14739-1), of PDF 2.0.
    Prc,
    /// Another, by its name.
    Other(String),
}

/// The view an artwork is shown from at first (13.6.3.1).
///
/// Which entry of a menu of views is marked at first:
///
/// ```
/// use tinker_pdf::three_d::InitialView;
///
/// let marked = |view: &InitialView| match view {
///     InitialView::Listed(place) => Some(*place),
///     _ => None, // It is none that the menu has.
/// };
/// assert_eq!(marked(&InitialView::Listed(2)), Some(2));
/// assert_eq!(marked(&InitialView::Artwork), None);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InitialView {
    /// One of [`Artwork::views`], by its place there.
    Listed(usize),
    /// One that the annotation or the stream states for itself.
    Own(Box<View>),
    /// The one the artwork itself has: the document states none.
    Artwork,
}

/// When an artwork is brought to life, and when it is put away (Table 299).
///
/// It is for a reader somebody works with. Whatever only draws a page shows the
/// artwork where it is to be active as soon as its page is open or seen, and the
/// annotation's normal appearance elsewhere (NOTE 2).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Activation {
    /// `/A`: what activates the annotation.
    pub activated: ActivatedBy,
    /// `/AIS`: what the artwork is once it is active.
    pub active: ArtworkState,
    /// `/D`: what deactivates the annotation.
    pub deactivated: DeactivatedBy,
    /// `/DIS`: what the artwork is after that.
    pub inactive: ArtworkState,
    /// `/TB`: whether a toolbar for the artwork is shown.
    pub toolbar: bool,
    /// `/NP`: whether the tree of its models and views is shown.
    pub navigation: bool,
    /// `/Style` and `/Window` (PDF 2.0): the window the artwork is shown in,
    /// apart from the page, or `None` where it is shown in its place on it.
    pub window: Option<Window>,
    /// `/Transparent` (PDF 2.0), as the file has it.
    pub transparent: bool,
}

/// What activates a 3D annotation (Table 299's `/A`), or a rich media one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActivatedBy {
    /// `/PO`: its page is opened.
    PageOpened,
    /// `/PV`: some of its page can be seen.
    PageSeen,
    /// `/XA`: a person or a script says so.
    Request,
}

/// What deactivates a 3D annotation (Table 299's `/D`), or a rich media one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeactivatedBy {
    /// `/PC`: its page is closed.
    PageClosed,
    /// `/PI`: nothing of its page can be seen any more.
    PageHidden,
    /// `/XD`: a person or a script says so.
    Request,
}

/// What an artwork is (Table 299's `/AIS` and `/DIS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArtworkState {
    /// `/U`: not read, or forgotten with all that was done to it.
    Uninstantiated,
    /// `/I`: read, and still.
    Instantiated,
    /// `/L`: read, and moved by its scripts and its motions.
    Live,
}

/// A window an artwork or rich media are shown in, apart from the page (PDF 2.0's
/// `/Window`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Window {
    /// `/Width`, in the units of the page.
    pub width: WindowSize,
    /// `/Height`.
    pub height: WindowSize,
    /// `/HAlign` and `/VAlign` of `/Position`: where it stands across and down.
    pub place: [WindowPlace; 2],
    /// `/HOffset` and `/VOffset` of `/Position`: how far it is from there.
    pub offset: [f64; 2],
}

/// How wide or how high a [`Window`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WindowSize {
    /// `/Default`: at first.
    pub first: i64,
    /// `/Max`.
    pub most: i64,
    /// `/Min`.
    pub least: i64,
}

/// Which end of what it is placed against a [`Window`] stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowPlace {
    /// `/Near`.
    Near,
    /// `/Center`.
    Centre,
    /// `/Far`.
    Far,
}

/// How a reader plays the motions an artwork has (13.6.3.2).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum AnimationStyle {
    /// `/None`: it does not. A script may.
    None,
    /// `/Linear`: from their beginning to their end, over and over.
    Linear(Playing),
    /// `/Oscillating`: to their end and back.
    Oscillating(Playing),
}

/// How often motions are played and how fast.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Playing {
    /// `/PC`: how many times, or `None` for without end.
    pub times: Option<u64>,
    /// `/TM`: how many times as fast as the artwork has them.
    pub speed: f64,
}

/// The units of an artwork (PDF 2.0's 3D units dictionary), in the three kinds
/// its keys tell apart by their first letter. They are as the file has them, and
/// nothing here is worked out by them.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Units {
    /// `/TSm`, `/TSn` and `/TU`.
    pub t: Unit,
    /// `/USm`, `/USn` and `/UU`.
    pub u: Unit,
    /// `/DSm`, `/DSn` and `/DU`.
    pub d: Unit,
}

/// One of an artwork's [`Units`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Unit {
    /// `/TU`, `/UU` or `/DU`: what it is called.
    pub name: Option<String>,
    /// The two numbers that go with it, the one whose key ends in `m` first,
    /// each one where it is not stated.
    pub scale: [f64; 2],
}

/// A view of an artwork (13.6.4): where it is seen from, and how it is drawn.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct View {
    /// The view's dictionary, where it is an object of its own. A markup
    /// annotation made in a view belongs to that object, and to no view that
    /// says the same (13.6.6).
    pub reference: Option<ObjRef>,
    /// `/XN`: its name for a person.
    pub name: Option<String>,
    /// `/IN`: its name for actions and scripts.
    pub internal_name: Option<String>,
    /// `/MS`: where it is seen from.
    pub camera: Camera,
    /// `/CO`: how far before the camera the point is that it turns about.
    pub orbit: Option<f64>,
    /// `/P`: how what the camera sees is laid on the page.
    pub projection: Projection,
    /// `/O`: a form XObject drawn on top of the artwork. It has no place, and is
    /// `None`, in a view that does not state both a camera and a projection.
    pub overlay: Option<ObjRef>,
    /// `/BG`: what the artwork is drawn over.
    pub background: Background,
    /// `/RM`: how its surfaces and edges are drawn, or `None` for as the artwork
    /// has them.
    pub render_mode: Option<RenderMode>,
    /// `/LS`: what lights it, or `None` for the artwork's own lights.
    pub lighting: Option<LightingScheme>,
    /// `/SA`: the planes it is cut by. `None` states nothing, and a list with
    /// nothing in it that there are none.
    pub cross_sections: Option<Vec<CrossSection>>,
    /// `/NA`: what becomes of single nodes. Of two for one node the later counts.
    pub nodes: Vec<NodeState>,
    /// `/NR`: whether every node is put back as the artwork has it before that.
    pub restores_nodes: bool,
}

/// Where a view is seen from (Table 304's `/MS`).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Camera {
    /// `/M`: from a place in the world, by `/C2W`. The twelve numbers are the
    /// camera's three axes and its place, three numbers each. It looks along its
    /// third axis, with the second up.
    Matrix([f64; 12]),
    /// `/U3D`: from a view node of the artwork, by the names on the way to it
    /// (`/U3DPath`).
    Node(Vec<NodeName>),
    /// From where the artwork's own view is: the document states no camera, or
    /// one that is not there.
    Artwork,
}

/// The name a document has for a node of an artwork.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeName {
    text: String,
    bytes: Vec<u8>,
}

impl NodeName {
    /// The name as text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Which node of a U3D file has the name, by its place among them.
    ///
    /// The document has the name in an encoding of PDF's and the file in its
    /// own, so it is their texts that are compared (13.6.4.7). A file whose
    /// name is not in the encoding it should be in is told by its bytes.
    ///
    /// The part of an artwork that a view hides, in the artwork itself:
    ///
    /// ```
    /// # let u3d =
    /// #     b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xD8\0\0\0\xD8\0\0\0\0\0\0\0j\0\0\0\
    /// # !\xFF\xFF\xFFK\0\0\0\0\0\0\0\x03\0box\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
    /// # \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0 A\0\0\0\0\0\0\0\0\
    /// # \0\0\x80?\0!\xFF\xFF\xFFN\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x03\0box\0\0\x80?\0\0\0\0\0\
    /// # \0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\
    /// # \0\0\0\0\0\0\0\xA0@\0\0\x80?\0\0";
    /// # let head = "%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
    /// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
    /// # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R /3DV 0 >> endobj
    /// # 6 0 obj << /Type /3DView /XN (Open) /NA [<< /Type /3DNode /N (lid) /V false >>] >> endobj
    /// # ";
    /// # let stream = format!(
    /// #     "5 0 obj << /Type /3D /Subtype /U3D /VA [6 0 R] /Length {} >> stream\n",
    /// #     u3d.len()
    /// # );
    /// # let file = [
    /// #     head.as_bytes(),
    /// #     stream.as_bytes(),
    /// #     u3d,
    /// #     b"\nendstream endobj trailer << /Root 1 0 R >>",
    /// # ]
    /// # .concat();
    /// # let document = tinker_pdf::Document::open(file)?;
    /// # let chest = document.page(0).ok_or("no page")?.artworks().remove(0);
    /// let scene = chest.scene(&document)?;
    /// let view = chest.initial_view().ok_or("it has none ready")?;
    /// let hidden = view.nodes[0].node.find(&scene.nodes).ok_or("it has no such part")?;
    /// assert_eq!(scene.nodes.at(hidden).map(|(name, _)| name.text()), Some("lid".into()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn find(&self, nodes: &scene::Palette<scene::Node>) -> Option<usize> {
        nodes.place(&self.text).or_else(|| nodes.place(&self.bytes))
    }
}

/// How what a camera sees is laid on the page (13.6.4.2).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Projection {
    /// `/Subtype`, and what goes with it.
    pub lens: Lens,
    /// `/CS`: between which planes the artwork is seen.
    pub clipping: Clipping,
}

impl Projection {
    /// What a view has that states none (Table 304's `/P`).
    pub(crate) const DEFAULT: Projection = Projection {
        lens: Lens::Perspective {
            field_of_view: FIELD_OF_VIEW,
            width: ConeWidth::Side(BoxSide::Width),
        },
        clipping: Clipping::Automatic,
    };
}

/// How a view brings an artwork onto its picture (Table 305's `/Subtype`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Lens {
    /// `/P`: what is farther is smaller.
    Perspective {
        /// `/FOV`: how wide the cone is that the camera sees, in degrees.
        field_of_view: f64,
        /// `/PS`: how wide that cone is in the picture.
        width: ConeWidth,
    },
    /// `/O`: what is farther is as large.
    Orthographic {
        /// `/OS`: how much of the page a unit of the world takes.
        scale: f64,
        /// `/OB`: the side of the annotation's rectangle that is multiplied by,
        /// or `None` for `/Absolute`.
        fitted: Option<BoxSide>,
    },
}

/// How wide the cone a camera sees is in the picture (Table 305's `/PS`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ConeWidth {
    /// So many units of the page.
    Units(f64),
    /// As a side of the 3D view box.
    Side(BoxSide),
}

/// A side of the 3D view box, or of an annotation's rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BoxSide {
    /// `/W`.
    Width,
    /// `/H`.
    Height,
    /// `/Min`: the shorter of the two.
    Shorter,
    /// `/Max`: the longer.
    Longer,
}

/// Between which planes an artwork is seen (Table 305's `/CS`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Clipping {
    /// `/ANF`: those that lose nothing of it, which are the reader's to find.
    Automatic,
    /// `/XNF`: those the view states, by how far they are before the camera.
    Stated {
        /// `/N`: nothing nearer is seen. `None` in a perspective that does not
        /// state it, which it has to.
        near: Option<f64>,
        /// `/F`: nothing farther is seen. `None` for no such plane.
        far: Option<f64>,
    },
}

/// What an artwork is drawn over (13.6.4.3).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Background {
    /// `/C`: red, green and blue, each from nought to one.
    pub colour: [f64; 3],
    /// `/EA`: whether it covers all of the annotation, and not the 3D view box
    /// alone.
    pub whole: bool,
}

const RENDER_STYLES: [(RenderStyle, &[u8]); 15] = [
    (RenderStyle::Solid, b"Solid"),
    (RenderStyle::SolidWireframe, b"SolidWireframe"),
    (RenderStyle::Transparent, b"Transparent"),
    (RenderStyle::TransparentWireframe, b"TransparentWireframe"),
    (RenderStyle::BoundingBox, b"BoundingBox"),
    (
        RenderStyle::TransparentBoundingBox,
        b"TransparentBoundingBox",
    ),
    (
        RenderStyle::TransparentBoundingBoxOutline,
        b"TransparentBoundingBoxOutline",
    ),
    (RenderStyle::Wireframe, b"Wireframe"),
    (RenderStyle::ShadedWireframe, b"ShadedWireframe"),
    (RenderStyle::HiddenWireframe, b"HiddenWireframe"),
    (RenderStyle::Vertices, b"Vertices"),
    (RenderStyle::ShadedVertices, b"ShadedVertices"),
    (RenderStyle::Illustration, b"Illustration"),
    (RenderStyle::SolidOutline, b"SolidOutline"),
    (RenderStyle::ShadedIllustration, b"ShadedIllustration"),
];

const LIGHTING_SCHEMES: [(LightingScheme, &[u8]); 12] = [
    (LightingScheme::Artwork, b"Artwork"),
    (LightingScheme::Unlit, b"None"),
    (LightingScheme::White, b"White"),
    (LightingScheme::Day, b"Day"),
    (LightingScheme::Night, b"Night"),
    (LightingScheme::Hard, b"Hard"),
    (LightingScheme::Primary, b"Primary"),
    (LightingScheme::Blue, b"Blue"),
    (LightingScheme::Red, b"Red"),
    (LightingScheme::Cube, b"Cube"),
    (LightingScheme::Cad, b"CAD"),
    (LightingScheme::Headlamp, b"Headlamp"),
];

/// A plane an artwork is cut by (13.6.4.6).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CrossSection {
    /// `/C`: a point of the world the plane goes through and is turned about.
    pub centre: [f64; 3],
    /// `/O`: `None` for the axis the plane is square to at first, and by how many
    /// degrees it is then turned about each of the other two, in their order.
    /// What is on the positive side of it is cut away. A plane whose file has
    /// anything but one `None` here is no plane.
    pub orientation: [Option<f64>; 3],
    /// `/PV`: whether the plane itself is drawn.
    pub shown: bool,
    /// `/PC` and `/PO`: in which colour, and how opaque.
    pub colour: [f64; 3],
    /// See [`Self::colour`].
    pub opacity: f64,
    /// `/IV`: whether the lines are drawn in which it cuts the artwork. Where the
    /// file does not say, a document that declares PDF 2.0 has them drawn and an
    /// earlier one has not.
    pub outlined: bool,
    /// `/IC`: in which colour.
    pub outline_colour: [f64; 3],
    /// `/ST` (PDF 2.0), as the file has it.
    pub section_transparency: bool,
    /// `/SC` (PDF 2.0), as the file has it.
    pub section_capping: bool,
}

/// What a view makes of one node of its artwork (13.6.4.7).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct NodeState {
    /// `/N`: which node.
    pub node: NodeName,
    /// `/O`: how opaque it is. A node that does not say is as the one it hangs
    /// from, here and in the next.
    pub opacity: Option<f64>,
    /// `/V`: whether it is seen at all.
    pub visible: Option<bool>,
    /// `/M`: how it is laid in the node it hangs from, as [`Camera::Matrix`] has
    /// its numbers, or `None` for as the artwork has it.
    pub matrix: Option<[f64; 12]>,
    /// `/RM` (PDF 2.0): how it is drawn, whatever the view's own says.
    pub render_mode: Option<RenderMode>,
}

/// Why an artwork was not read.
///
/// What to say in the place of an artwork that is not shown:
///
/// ```
/// use tinker_pdf::three_d::{ArtworkError, ArtworkFormat};
///
/// let told = |error: &ArtworkError| match error {
///     ArtworkError::Format(ArtworkFormat::Prc) => {
///         "It has to be written as U3D first.".to_string()
///     }
///     ArtworkError::NoStream => "The document does not bring it.".to_string(),
///     other => format!("It cannot be read: {other}."),
/// };
/// let error = ArtworkError::Format(ArtworkFormat::Prc);
/// assert_eq!(told(&error), "It has to be written as U3D first.");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArtworkError {
    /// The annotation names no stream.
    ///
    /// Remedy: have the program that made the document write the artwork again.
    NoStream,
    /// The stream's data cannot be read.
    ///
    /// Remedy: get a whole copy of the file.
    Unreadable,
    /// It is in a format that is not read here.
    ///
    /// Remedy: have the artwork written as U3D.
    Format(ArtworkFormat),
    /// Its bytes are not what they should be.
    Scene(scene::SceneError),
}

impl core::fmt::Display for ArtworkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ArtworkError::NoStream => f.write_str("the annotation names no stream of artwork"),
            ArtworkError::Unreadable => f.write_str("the artwork's stream cannot be read"),
            ArtworkError::Format(format) => {
                let name = match format {
                    ArtworkFormat::U3d => "U3D",
                    ArtworkFormat::Prc => "PRC",
                    ArtworkFormat::Other(name) => name,
                };
                write!(f, "artwork in the format /{name} is not read")
            }
            ArtworkError::Scene(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ArtworkError {}

impl Artwork {
    /// The view it is shown from at first, or `None` where that is the artwork's
    /// own.
    #[must_use]
    pub fn initial_view(&self) -> Option<&View> {
        match &self.initial {
            InitialView::Listed(at) => self.views.get(*at),
            InitialView::Own(view) => Some(view),
            InitialView::Artwork => None,
        }
    }

    /// Reads the artwork itself out of its stream: a scene of nodes, models,
    /// lights and views, each thing in it decoded when it is asked for, and the
    /// images of its textures by this engine's own decoders.
    ///
    /// # Errors
    ///
    /// As [`ArtworkError`] says. A stream that does not name its format, as it
    /// has to, is read as U3D if it is.
    ///
    /// The parts of an artwork by their names, for a list beside it:
    ///
    /// ```
    /// # let u3d =
    /// #     b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xD8\0\0\0\xD8\0\0\0\0\0\0\0j\0\0\0\
    /// # !\xFF\xFF\xFFK\0\0\0\0\0\0\0\x03\0box\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
    /// # \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0 A\0\0\0\0\0\0\0\0\
    /// # \0\0\x80?\0!\xFF\xFF\xFFN\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x03\0box\0\0\x80?\0\0\0\0\0\
    /// # \0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\
    /// # \0\0\0\0\0\0\0\xA0@\0\0\x80?\0\0";
    /// # let head = "%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
    /// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
    /// # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R >> endobj
    /// # ";
    /// # let stream =
    /// #     format!("5 0 obj << /Type /3D /Subtype /U3D /Length {} >> stream\n", u3d.len());
    /// # let file = [
    /// #     head.as_bytes(),
    /// #     stream.as_bytes(),
    /// #     u3d,
    /// #     b"\nendstream endobj trailer << /Root 1 0 R >>",
    /// # ]
    /// # .concat();
    /// let document = tinker_pdf::Document::open(file)?;
    /// let chest = document.page(0).ok_or("no page")?.artworks().remove(0);
    /// let scene = chest.scene(&document)?;
    /// let names: Vec<_> = scene.nodes.iter().map(|(name, _)| name.text().into_owned()).collect();
    /// assert_eq!(names, ["box", "lid"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn scene(&self, document: &Document) -> Result<scene::Scene<'static>, ArtworkError> {
        let decoded = |stream| document.inner.stream_decoded(stream).ok();
        let held = &crate::limits::of(&document.inner).artwork;
        scene_of(self.format.as_ref(), self.stream, held, decoded)
    }
}

/// The scene in a stream of a format, whose data `decoded` gives, held to `held`.
fn scene_of(
    format: Option<&ArtworkFormat>,
    stream: Option<ObjRef>,
    held: &ArtworkLimits,
    decoded: impl FnOnce(ObjRef) -> Option<Vec<u8>>,
) -> Result<scene::Scene<'static>, ArtworkError> {
    match format {
        None | Some(ArtworkFormat::U3d) => {}
        Some(other) => return Err(ArtworkError::Format(other.clone())),
    }
    let bytes = decoded(stream.ok_or(ArtworkError::NoStream)?);
    let bytes = bytes.ok_or(ArtworkError::Unreadable)?;
    let scene = scene::Scene::parse(bytes).map_err(ArtworkError::Scene)?;
    let scene = scene.with_places(held.max_instances);
    Ok(scene.with_decoder(texture::decoded))
}

/// The scene in a file of U3D (ECMA-363) that stands by itself. It decodes the
/// images of its textures by this engine's own decoders, as one out of a
/// document does ([`Artwork::scene`]).
///
/// # Errors
///
/// As [`scene::Scene::parse`] says.
///
/// A file of an artwork by itself, looked at before it is put into a document:
///
/// ```
/// # let file =
/// #     b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0\xD8\0\0\0\xD8\0\0\0\0\0\0\0j\0\0\0\
/// # !\xFF\xFF\xFFK\0\0\0\0\0\0\0\x03\0box\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0 A\0\0\0\0\0\0\0\0\
/// # \0\0\x80?\0!\xFF\xFF\xFFN\0\0\0\0\0\0\0\x03\0lid\x01\0\0\0\x03\0box\0\0\x80?\0\0\0\0\0\
/// # \0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\
/// # \0\0\0\0\0\0\0\xA0@\0\0\x80?\0\0"
/// #         .to_vec();
/// use tinker_pdf::three_d::read_scene;
///
/// let scene = read_scene(file)?;
/// assert_eq!(
///     (scene.nodes.len(), scene.models.len()),
///     (2, 0),
///     "a box that nothing is drawn of"
/// );
/// assert!(read_scene(b"%PDF-1.7".to_vec()).is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn read_scene(bytes: Vec<u8>) -> Result<scene::Scene<'static>, scene::SceneError> {
    let scene = scene::Scene::parse(bytes)?;
    Ok(scene.with_decoder(texture::decoded))
}

/// A picture of a scene as a bitmap of sixteen bits a component, opaque.
///
/// A picture of an artwork as a file, seen from where all of it is in the picture:
///
/// ```
/// # let file =
/// #     b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
/// # \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
/// # Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
/// # \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
/// # \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
/// # \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
/// # \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
/// # \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
/// # \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
/// # \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
/// # \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
/// # \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
/// # \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \x80?\0\0\0"
/// #         .to_vec();
/// use tinker_pdf::three_d::scene::{Budget, Shot, Viewpoint};
/// use tinker_pdf::three_d::{bitmap, read_scene};
///
/// let scene = read_scene(file)?;
/// let mut shot = Shot::new([64, 64], Viewpoint::fitting(24.0));
/// shot.background = [0.0, 0.0, 0.4];
/// let picture = scene.draw(&shot, &mut Budget::new())?;
/// let image = bitmap(&picture);
/// let ground = &image.data[..6]; // Three samples of two bytes.
/// assert!(image.data.chunks_exact(6).any(|pixel| pixel != ground), "it is in the picture");
/// assert!(image.to_png().is_some_and(|file| file.starts_with(b"\x89PNG")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn bitmap(picture: &scene::Picture) -> Bitmap {
    of_pixels(picture.size, &picture.pixels)
}

/// A window of a picture that is made ready, as a bitmap: so many pixels wide
/// and high, from the one so many to the right and down from the first
/// ([`scene::Staged::draw`]). Beside it stands whether a pixel of it lacks
/// something, as [`scene::Picture::crowded`] says of a whole one.
///
/// `None` for one that is larger than the picture, or than there is room for.
///
/// A large picture of an artwork, drawn a tile at a time:
///
/// ```
/// # let file =
/// #     b"U3D\0\x18\0\0\0\0\0\0\0\0\0\x03\0\x04\0\0\0X\x02\0\0X\x02\0\0\0\0\0\0j\0\0\0\
/// # \x14\xFF\xFF\xFF\xA8\0\0\0\0\0\0\0\x05\0sheet\0\0\0\0\0\0\0\0\0\x02\0\0\0\"\xFF\xFF\xFF\
/// # Y\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\
/// # \x06\0square\x03\0\0\0\0\0\0E\xFF\xFF\xFF\x1E\0\0\0\0\0\0\0\x05\0sheet\x01\0\0\0\x01\0\
/// # \0\0\x01\0\0\0\x01\0\0\0\x05\0paint\0\01\xFF\xFF\xFFp\0\0\0\0\0\0\0\x06\0square\0\0\0\0\
/// # \x01\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\
/// # \0\0\0\0\0\x04\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80?\0\0\x80?\0\0\x80?\0\0\
/// # \x80?\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0;\xFF\xFF\xFFt\0\0\0\0\0\0\0\x06\0square\
/// # \0\0\0\0\x02\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\xBF\0\0\0\0\0\0\
/// # \x80\xBF\0\0\x80?\0\0\0\0\0\0\x80\xBF\0\0\x80?\0\0\0\0\0\0\x80?\0\0\x80\xBF\0\0\0\0\0\0\
/// # \x80?\0\0\0\0\0\0\0\0\x01\0\0\0\x02\0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x03\0\0\0S\xFF\xFF\
/// # \xFF(\0\0\0\0\0\0\0\x05\0paint\0\0\0\0\0\0\0\0\x17\x06\0\0\x06\x06\0\0\x01\0\0\0\0\0\0\
/// # \0\0\0\0\0\x03\0redT\xFF\xFF\xFFA\0\0\0\0\0\0\0\x03\0red\"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \0\0\0\x80?\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
/// # \x80?\0\0\0"
/// #         .to_vec();
/// use tinker_pdf::three_d::scene::{Budget, Shot, Viewpoint};
/// use tinker_pdf::three_d::{bitmap, read_scene, window};
///
/// let scene = read_scene(file)?;
/// let shot = Shot::new([64, 64], Viewpoint::fitting(24.0));
/// let staged = scene.stage(&shot, &mut Budget::new())?;
/// let mut rows = Vec::new();
/// for from in [0, 32] {
///     let (tile, lacks_something) =
///         window(&staged, [0, from], [64, 32]).ok_or("too large")?;
///     assert!(!lacks_something);
///     rows.extend(tile.data);
/// }
/// let whole = scene.draw(&shot, &mut Budget::new())?;
/// assert_eq!(rows, bitmap(&whole).data);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn window(staged: &scene::Staged, from: [u32; 2], size: [u32; 2]) -> Option<(Bitmap, bool)> {
    let ([wide, high], [most_wide, most_high]) = (size, staged.size());
    if wide > most_wide || high > most_high {
        return None;
    }
    let count = usize::try_from(u64::from(wide) * u64::from(high)).ok()?;
    let mut pixels: Vec<[u16; 3]> = Vec::new();
    pixels.try_reserve_exact(count).ok()?;
    pixels.resize(count, [0; 3]);
    let crowded = staged.draw(from, size, &mut pixels);
    Some((of_pixels(size, &pixels), crowded))
}

/// Pixels row by row from the top, as a bitmap has them.
fn of_pixels([width, height]: [u32; 2], pixels: &[[u16; 3]]) -> Bitmap {
    let format = PixelFormat::Rgb16;
    let samples = pixels.iter().flatten();
    Bitmap {
        width,
        height,
        format,
        stride: width as usize * format.pixel_bytes(),
        data: samples.flat_map(|sample| sample.to_be_bytes()).collect(),
        warnings: Vec::new(),
        premultiplied: false,
        stats: None,
        space: BitmapSpace::Srgb,
    }
}

impl Page {
    /// What each of the page's 3D annotations shows, in the order of `/Annots`.
    ///
    /// Those among the annotations that [`Page::annotation_list`] lists, which says
    /// how many the page has after them ([`crate::AnnotationList::dropped`]);
    /// [`Document::artwork`] reads any one of them.
    ///
    /// The pages of a document that have something on them to be turned about:
    ///
    /// ```
    /// # let file = b"%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
    /// # 2 0 obj << /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
    /// # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R >> endobj
    /// # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 >> stream
    /// #
    /// # endstream endobj
    /// # 6 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >> endobj
    /// # trailer << /Root 1 0 R >>
    /// # ";
    /// let document = tinker_pdf::Document::open(&file[..])?;
    /// let mut pages = document.pages();
    /// pages.retain(|page| page.artworks().iter().any(|artwork| artwork.interactive));
    /// assert_eq!(pages.iter().map(|page| page.index()).collect::<Vec<_>>(), [0]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn artworks(&self) -> Vec<Artwork> {
        let doc = &*self.doc;
        let Ok(object) = doc.get(self.inner.reference) else {
            return Vec::new();
        };
        let mut held = None;
        let Some(annotations) = object
            .as_dict()
            .and_then(|page| value(doc, page, b"Annots", &mut held))
            .and_then(Object::as_array)
        else {
            return Vec::new();
        };
        let mut copies = Copies::new(crate::limits::of(doc).artwork.max_artwork_bytes);
        annotations
            .iter()
            .take(MAX_ANNOTS)
            .filter_map(|entry| {
                let mut held = None;
                let dict = followed(doc, entry, &mut held).as_dict()?;
                read(doc, entry.as_objref(), dict, &mut copies)
            })
            .collect()
    }
}

impl Document {
    /// What a 3D annotation shows, or `None` where the reference names no 3D
    /// annotation.
    ///
    /// What an annotation shows that somebody clicked, if it is an artwork:
    ///
    /// ```
    /// # let file = b"%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
    /// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >> endobj
    /// # 4 0 obj << /Type /Annot /Subtype /3D /Rect [20 20 120 80] /3DD 5 0 R >> endobj
    /// # 5 0 obj << /Type /3D /Subtype /U3D /Length 0 >> stream
    /// #
    /// # endstream endobj
    /// # trailer << /Root 1 0 R >>
    /// # ";
    /// let document = tinker_pdf::Document::open(&file[..])?;
    /// let clicked = &document.page(0).ok_or("no page")?.annotations()[0];
    /// let clicked = clicked.reference.ok_or("it has no object")?;
    /// let artwork = document.artwork(clicked).ok_or("it is a note")?;
    /// assert_eq!((artwork.annotation, artwork.view_box[2]), (Some(clicked), 50.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn artwork(&self, annotation: ObjRef) -> Option<Artwork> {
        let doc = &*self.inner;
        let object = doc.get(annotation).ok()?;
        let mut copies = Copies::new(crate::limits::of(doc).artwork.max_artwork_bytes);
        read(doc, Some(annotation), object.as_dict()?, &mut copies)
    }
}

/// What the annotation `dict` shows, or `None` where it is no 3D annotation.
pub(crate) fn read(
    doc: &CosDocument,
    annotation: Option<ObjRef>,
    dict: &Dict,
    copies: &mut Copies,
) -> Option<Artwork> {
    if name_of(doc, dict, b"Subtype").as_deref() != Some(b"3D") {
        return None;
    }
    let refused = copies.refused();
    let mut reader = Reader::new(doc, copies);
    let (stream, shared) = reader.source(dict);
    let object = stream.map(|stream| doc.resolve(&Object::Ref(stream)));
    let entries = object.as_deref().and_then(Object::as_dict);
    let format = entries.and_then(|entries| reader.format(entries));
    let views = entries.map(|entries| reader.views(entries));
    let views = views.unwrap_or_default();
    let initial = reader.initial(dict, entries, &views);
    let animation = entries.map(|entries| reader.animation(entries));
    let script = entries.and_then(|entries| reader.stream(entries, b"OnInstantiate"));
    let units = reader.units(dict);
    let view_box = numbers(doc, dict, b"3DB").map_or_else(
        || {
            let (x0, y0, x1, y1) = rect_of(doc, dict);
            let (x, y) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
            [-x, -y, x, y]
        },
        |[x0, y0, x1, y1]: [f64; 4]| [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)],
    );
    Some(Artwork {
        annotation,
        stream,
        shared,
        format,
        view_box,
        interactive: reader.flag(dict, b"3DI", true),
        activation: reader.activation(dict),
        views: views.list,
        initial,
        animation: animation.unwrap_or(AnimationStyle::None),
        units,
        script,
        incomplete: reader.copies.refused() > refused,
    })
}

/// The views of a `/VA`, and the place each has there: an entry that is no view
/// is not among them and has its place all the same.
#[derive(Default)]
struct Views {
    list: Vec<View>,
    places: Vec<usize>,
}

/// Reads the dictionaries round an artwork, some of which rich media have too.
pub(crate) struct Reader<'r> {
    doc: &'r CosDocument,
    copies: &'r mut Copies,
    /// Whether the document declares PDF 2.0 or a later version.
    two: bool,
}

impl<'r> Reader<'r> {
    pub(crate) fn new(doc: &'r CosDocument, copies: &'r mut Copies) -> Reader<'r> {
        Reader {
            doc,
            copies,
            two: doc.declared_version() >= (2, 0),
        }
    }
}

impl Reader<'_> {
    /// The stream `/3DD` names, and the reference dictionary it does so through.
    fn source(&self, annotation: &Dict) -> (Option<ObjRef>, Option<ObjRef>) {
        if let Some(stream) = self.stream(annotation, b"3DD") {
            return (Some(stream), None);
        }
        let mut held = None;
        let Some(shared) = value(self.doc, annotation, b"3DD", &mut held).and_then(Object::as_dict)
        else {
            return (None, None);
        };
        let stream = self.stream(shared, b"3DD");
        let named = annotation.get_ref(self.doc.intern(b"3DD"));
        (stream, named.filter(|_| stream.is_some()))
    }

    fn format(&mut self, stream: &Dict) -> Option<ArtworkFormat> {
        Some(match &*name_of(self.doc, stream, b"Subtype")? {
            b"U3D" => ArtworkFormat::U3d,
            b"PRC" => ArtworkFormat::Prc,
            _ => ArtworkFormat::Other(self.copies.name(self.doc, stream, b"Subtype")?),
        })
    }

    fn views(&mut self, stream: &Dict) -> Views {
        let mut views = Views::default();
        let mut held = None;
        let listed = value(self.doc, stream, b"VA", &mut held).and_then(Object::as_array);
        for (place, entry) in listed.into_iter().flatten().enumerate() {
            if place == limits::MAX_ARRAY_LEN || !self.copies.charge(size_of::<View>()) {
                break;
            }
            let mut held = None;
            if let Some(dict) = followed(self.doc, entry, &mut held).as_dict() {
                views.list.push(self.view(entry.as_objref(), dict));
                views.places.push(place);
            }
        }
        views
    }

    /// The view an artwork is shown from at first: the annotation's, else the
    /// stream's, else the first of the stream's list, else the artwork's own.
    /// One that names nothing leaves it to the next.
    fn initial(&mut self, annotation: &Dict, stream: Option<&Dict>, views: &Views) -> InitialView {
        let chosen = self.chosen(annotation, b"3DV", views);
        let chosen = chosen.or_else(|| self.chosen(stream?, b"DV", views));
        chosen.unwrap_or(match views.list.first() {
            Some(_) => InitialView::Listed(0),
            None => InitialView::Artwork,
        })
    }

    /// The view the entry at `key` states or names.
    fn chosen(&mut self, dict: &Dict, key: &[u8], views: &Views) -> Option<InitialView> {
        let entry = dict.get(self.doc.intern(key))?;
        let reference = entry.as_objref();
        let same = |view: &View| view.reference == reference;
        if let Some(at) = views
            .list
            .iter()
            .position(same)
            .filter(|_| reference.is_some())
        {
            return Some(InitialView::Listed(at));
        }
        let mut held = None;
        let object = followed(self.doc, entry, &mut held);
        let listed = if let Some(place) = object.as_int() {
            let place = usize::try_from(place).ok()?;
            views.places.iter().position(|at| *at == place)
        } else if let Some(name) = object.as_name() {
            match &*self.doc.name_bytes(name)? {
                b"F" => Some(0),
                b"L" => views.list.len().checked_sub(1),
                // `/D` is the stream's own, which is asked next.
                _ => None,
            }
        } else if let Some(string) = object.as_string() {
            if !self.copies.charge(string.bytes.len()) {
                return None;
            }
            let name = decode_text_string(&string.bytes);
            let named = |view: &View| view.internal_name.as_ref() == Some(&name);
            views.list.iter().position(named)
        } else {
            let view = object.as_dict()?;
            if !self.copies.charge(size_of::<View>()) {
                return None;
            }
            return Some(InitialView::Own(Box::new(self.view(reference, view))));
        };
        listed
            .filter(|at| *at < views.list.len())
            .map(InitialView::Listed)
    }

    pub(crate) fn view(&mut self, reference: Option<ObjRef>, dict: &Dict) -> View {
        let doc = self.doc;
        let camera = self.camera(dict);
        let mut held = None;
        let projection = value(doc, dict, b"P", &mut held).and_then(Object::as_dict);
        let placed = camera != Camera::Artwork && projection.is_some();
        let mut held = None;
        let background = value(doc, dict, b"BG", &mut held).and_then(Object::as_dict);
        let mut held = None;
        let lighting = value(doc, dict, b"LS", &mut held).and_then(Object::as_dict);
        View {
            reference,
            name: self.copies.text(doc, dict, b"XN"),
            internal_name: self.copies.text(doc, dict, b"IN"),
            orbit: number(self.doc, dict, b"CO").filter(|far| *far >= 0.0),
            projection: self.projection(projection),
            overlay: self.stream(dict, b"O").filter(|_| placed),
            background: self.background(background),
            render_mode: self.render_mode(dict),
            lighting: lighting.and_then(|dict| one_of(doc, dict, b"Subtype", &LIGHTING_SCHEMES)),
            cross_sections: self.cross_sections(dict),
            nodes: self.nodes(dict),
            restores_nodes: self.flag(dict, b"NR", false),
            camera,
        }
    }

    fn camera(&mut self, view: &Dict) -> Camera {
        let stated = match name_of(self.doc, view, b"MS").as_deref() {
            Some(b"M") => numbers(self.doc, view, b"C2W").map(Camera::Matrix),
            Some(b"U3D") => self.path(view).map(Camera::Node),
            _ => None,
        };
        stated.unwrap_or(Camera::Artwork)
    }

    /// `/U3DPath`: one name, or several from the root of the artwork down.
    fn path(&mut self, view: &Dict) -> Option<Vec<NodeName>> {
        let mut held = None;
        let path = value(self.doc, view, b"U3DPath", &mut held)?;
        let Some(names) = path.as_array() else {
            return Some(vec![self.node_name(path)?]);
        };
        let names = names.iter().take(limits::MAX_ARRAY_LEN).map(|name| {
            let mut held = None;
            let name = followed(self.doc, name, &mut held);
            self.node_name(name)
        });
        let names: Vec<NodeName> = names.collect::<Option<_>>()?;
        (!names.is_empty()).then_some(names)
    }

    fn node_name(&mut self, object: &Object) -> Option<NodeName> {
        let bytes = &object.as_string()?.bytes;
        let cost = size_of::<NodeName>() + 2 * bytes.len();
        self.copies.charge(cost).then(|| NodeName {
            text: decode_text_string(bytes),
            bytes: bytes.to_vec(),
        })
    }

    fn projection(&self, stated: Option<&Dict>) -> Projection {
        let doc = self.doc;
        let Some(dict) = stated else {
            return Projection::DEFAULT;
        };
        let orthographic = name_of(doc, dict, b"Subtype").as_deref() == Some(b"O");
        let lens = if orthographic {
            let scale = number(self.doc, dict, b"OS").filter(|scale| *scale > 0.0);
            Lens::Orthographic {
                scale: scale.unwrap_or(1.0),
                fitted: one_of(doc, dict, b"OB", &BOX_SIDES),
            }
        } else {
            let angle = number(self.doc, dict, b"FOV");
            let angle = angle.filter(|angle| (0.0..=180.0).contains(angle));
            let units = number(self.doc, dict, b"PS").filter(|units| *units > 0.0);
            let side = one_of(doc, dict, b"PS", &BOX_SIDES).unwrap_or(BoxSide::Width);
            Lens::Perspective {
                field_of_view: angle.unwrap_or(FIELD_OF_VIEW),
                width: units.map_or(ConeWidth::Side(side), ConeWidth::Units),
            }
        };
        let stated = name_of(doc, dict, b"CS").as_deref() == Some(b"XNF");
        let clipping = if stated {
            let near = number(self.doc, dict, b"N");
            Clipping::Stated {
                near: if orthographic {
                    Some(near.filter(|near| *near >= 0.0).unwrap_or(0.0))
                } else {
                    near.filter(|near| *near > 0.0)
                },
                far: number(self.doc, dict, b"F"),
            }
        } else {
            Clipping::Automatic
        };
        Projection { lens, clipping }
    }

    fn background(&self, stated: Option<&Dict>) -> Background {
        let colour = stated.filter(|dict| {
            let named = |key: &[u8], only: &[u8]| {
                name_of(self.doc, dict, key).is_none_or(|name| *name == *only)
            };
            let mut held = None;
            let space = value(self.doc, dict, b"CS", &mut held);
            named(b"Subtype", b"SC")
                && named(b"CS", b"DeviceRGB")
                && space.is_none_or(|space| space.as_array().is_none())
        });
        let colour = colour.and_then(|dict| numbers(self.doc, dict, b"C"));
        Background {
            colour: colour.map_or(WHITE, |colour: [f64; 3]| colour.map(share)),
            whole: stated.is_some_and(|dict| self.flag(dict, b"EA", false)),
        }
    }

    /// `/RM`, of a view or of a node. One of a style nobody knows is ignored
    /// whole (Table 307).
    fn render_mode(&self, dict: &Dict) -> Option<RenderMode> {
        let mut held = None;
        let stated = value(self.doc, dict, b"RM", &mut held)?.as_dict()?;
        let style = one_of(self.doc, stated, b"Subtype", &RENDER_STYLES)?;
        // It begins with what the table has where nothing is stated.
        let mut mode = RenderMode::new(style);
        if let Some(colour) = self.colour(stated, b"AC") {
            mode.edge_colour = colour;
        }
        mode.face_colour = self.colour(stated, b"FC");
        if let Some(opacity) = number(self.doc, stated, b"O") {
            mode.opacity = share(opacity);
        }
        if let Some(crease) = number(self.doc, stated, b"CV") {
            mode.crease = crease;
        }
        Some(mode)
    }

    fn cross_sections(&mut self, view: &Dict) -> Option<Vec<CrossSection>> {
        let mut held = None;
        let listed = value(self.doc, view, b"SA", &mut held)?.as_array()?;
        let mut sections = Vec::new();
        for entry in listed.iter().take(limits::MAX_ARRAY_LEN) {
            if !self.copies.charge(size_of::<CrossSection>()) {
                break;
            }
            let mut held = None;
            if let Some(dict) = followed(self.doc, entry, &mut held).as_dict() {
                sections.push(self.cross_section(dict));
            }
        }
        Some(sections)
    }

    fn cross_section(&self, dict: &Dict) -> CrossSection {
        CrossSection {
            centre: numbers(self.doc, dict, b"C").unwrap_or([0.0; 3]),
            orientation: self
                .orientation(dict)
                .unwrap_or([None, Some(0.0), Some(0.0)]),
            shown: self.flag(dict, b"PV", true),
            colour: self.colour(dict, b"PC").unwrap_or(WHITE),
            opacity: number(self.doc, dict, b"PO").map_or(0.5, share),
            outlined: self.flag(dict, b"IV", self.two),
            outline_colour: self.colour(dict, b"IC").unwrap_or([0.0, 1.0, 0.0]),
            section_transparency: self.flag(dict, b"ST", false),
            section_capping: self.flag(dict, b"SC", false),
        }
    }

    /// `/O` of a cross-section: three entries, each a number or null.
    fn orientation(&self, dict: &Dict) -> Option<[Option<f64>; 3]> {
        let mut held = None;
        let array = value(self.doc, dict, b"O", &mut held)?.as_array()?;
        let mut out = [None; 3];
        if array.len() != out.len() {
            return None;
        }
        for (turn, entry) in out.iter_mut().zip(array) {
            let mut held = None;
            let entry = followed(self.doc, entry, &mut held);
            *turn = match entry.as_number() {
                Some(turn) => Some(turn),
                None if matches!(entry, Object::Null) => None,
                None => return None,
            };
        }
        Some(out)
    }

    fn nodes(&mut self, view: &Dict) -> Vec<NodeState> {
        let mut held = None;
        let listed = value(self.doc, view, b"NA", &mut held).and_then(Object::as_array);
        let mut nodes = Vec::new();
        for entry in listed.into_iter().flatten().take(limits::MAX_ARRAY_LEN) {
            if !self.copies.charge(size_of::<NodeState>()) {
                break;
            }
            let mut held = None;
            let node = followed(self.doc, entry, &mut held).as_dict();
            nodes.extend(node.and_then(|dict| self.node(dict)));
        }
        nodes
    }

    /// A node dictionary, which has to say which node it is about.
    fn node(&mut self, dict: &Dict) -> Option<NodeState> {
        let mut held = None;
        let name = value(self.doc, dict, b"N", &mut held)?;
        let mut held = None;
        Some(NodeState {
            node: self.node_name(name)?,
            opacity: number(self.doc, dict, b"O").map(share),
            visible: value(self.doc, dict, b"V", &mut held).and_then(Object::as_bool),
            matrix: numbers(self.doc, dict, b"M"),
            render_mode: self.render_mode(dict),
        })
    }

    fn activation(&self, annotation: &Dict) -> Activation {
        let doc = self.doc;
        let none = Dict::default();
        let mut held = None;
        let stated = value(doc, annotation, b"3DA", &mut held).and_then(Object::as_dict);
        let dict = stated.unwrap_or(&none);
        let activated = one_of(
            doc,
            dict,
            b"A",
            &[
                (ActivatedBy::PageOpened, b"PO"),
                (ActivatedBy::PageSeen, b"PV"),
            ],
        );
        let deactivated = one_of(
            doc,
            dict,
            b"D",
            &[
                (DeactivatedBy::PageClosed, b"PC"),
                (DeactivatedBy::Request, b"XD"),
            ],
        );
        let states = [
            (ArtworkState::Uninstantiated, &b"U"[..]),
            (ArtworkState::Instantiated, b"I"),
            (ArtworkState::Live, b"L"),
        ];
        // Table 299 has no `/U` for an artwork that is brought to life.
        let active = one_of(doc, dict, b"AIS", &states[1..]);
        let inactive = one_of(doc, dict, b"DIS", &states);
        let windowed = name_of(doc, dict, b"Style").as_deref() == Some(b"Windowed");
        Activation {
            activated: activated.unwrap_or(ActivatedBy::Request),
            active: active.unwrap_or(ArtworkState::Live),
            deactivated: deactivated.unwrap_or(DeactivatedBy::PageHidden),
            inactive: inactive.unwrap_or(ArtworkState::Uninstantiated),
            toolbar: self.flag(dict, b"TB", true),
            navigation: self.flag(dict, b"NP", false),
            window: windowed.then(|| self.window(dict)),
            transparent: self.flag(dict, b"Transparent", false),
        }
    }

    /// `/Window` of an activation dictionary, or of the presentation of rich media.
    pub(crate) fn window(&self, activation: &Dict) -> Window {
        let doc = self.doc;
        let none = Dict::default();
        let mut held = None;
        let stated = value(doc, activation, b"Window", &mut held).and_then(Object::as_dict);
        let window = stated.unwrap_or(&none);
        let size = |key: &[u8], [first, most, least]: [i64; 3]| {
            let mut held = None;
            let stated = value(doc, window, key, &mut held).and_then(Object::as_dict);
            let size = stated.unwrap_or(&none);
            let length = |key: &[u8], default: i64| {
                let mut held = None;
                let length = value(doc, size, key, &mut held).and_then(Object::as_int);
                length.filter(|length| *length > 0).unwrap_or(default)
            };
            WindowSize {
                first: length(b"Default", first),
                most: length(b"Max", most),
                least: length(b"Min", least),
            }
        };
        let mut held = None;
        let stated = value(doc, window, b"Position", &mut held).and_then(Object::as_dict);
        let position = stated.unwrap_or(&none);
        let place = |key: &[u8], default: WindowPlace| {
            let places = [
                (WindowPlace::Near, &b"Near"[..]),
                (WindowPlace::Centre, b"Center"),
                (WindowPlace::Far, b"Far"),
            ];
            one_of(doc, position, key, &places).unwrap_or(default)
        };
        let offset = |key: &[u8]| number(self.doc, position, key).unwrap_or(18.0);
        Window {
            width: size(b"Width", [288, 576, 72]),
            height: size(b"Height", [216, 432, 72]),
            place: [
                place(b"HAlign", WindowPlace::Far),
                place(b"VAlign", WindowPlace::Near),
            ],
            offset: [offset(b"HOffset"), offset(b"VOffset")],
        }
    }

    pub(crate) fn units(&mut self, annotation: &Dict) -> Option<Units> {
        let mut held = None;
        let dict = value(self.doc, annotation, b"3DU", &mut held)?.as_dict()?;
        let mut unit = |name: &[u8], scale: [&[u8]; 2]| Unit {
            name: self.copies.text(self.doc, dict, name),
            scale: scale.map(|key| number(self.doc, dict, key).unwrap_or(1.0)),
        };
        Some(Units {
            t: unit(b"TU", [b"TSm", b"TSn"]),
            u: unit(b"UU", [b"USm", b"USn"]),
            d: unit(b"DU", [b"DSm", b"DSn"]),
        })
    }

    fn animation(&self, stream: &Dict) -> AnimationStyle {
        self.motions(stream, b"AN", [b"PC", b"TM"], 0)
    }

    /// How motions are played by the dictionary at `key`, which has how often and how fast at
    /// `keys`, and is of `often` times where it does not say.
    pub(crate) fn motions(
        &self,
        dict: &Dict,
        key: &[u8],
        keys: [&[u8]; 2],
        often: i64,
    ) -> AnimationStyle {
        let mut held = None;
        let Some(style) = value(self.doc, dict, key, &mut held).and_then(Object::as_dict) else {
            return AnimationStyle::None;
        };
        let [times, speed] = keys;
        let mut held = None;
        let times = value(self.doc, style, times, &mut held).and_then(Object::as_int);
        let speed = number(self.doc, style, speed).filter(|speed| *speed > 0.0);
        let playing = Playing {
            times: u64::try_from(times.unwrap_or(often)).ok(),
            speed: speed.unwrap_or(1.0),
        };
        match name_of(self.doc, style, b"Subtype").as_deref() {
            Some(b"Linear") => AnimationStyle::Linear(playing),
            Some(b"Oscillating") => AnimationStyle::Oscillating(playing),
            _ => AnimationStyle::None,
        }
    }

    /// The stream the entry at `key` names. A stream is always an object of its
    /// own (7.3.8).
    fn stream(&self, dict: &Dict, key: &[u8]) -> Option<ObjRef> {
        let reference = dict.get_ref(self.doc.intern(key))?;
        let object = self.doc.resolve(&Object::Ref(reference));
        object.as_stream().map(|_| reference)
    }

    fn flag(&self, dict: &Dict, key: &[u8], default: bool) -> bool {
        let mut held = None;
        value(self.doc, dict, key, &mut held)
            .and_then(Object::as_bool)
            .unwrap_or(default)
    }

    /// An array of `/DeviceRGB` and three numbers. Any other space is nothing,
    /// and the default is used in its place.
    fn colour(&self, dict: &Dict, key: &[u8]) -> Option<[f64; 3]> {
        let mut held = None;
        let array = value(self.doc, dict, key, &mut held)?.as_array()?;
        let [space, channels @ ..] = array else {
            return None;
        };
        let mut held = None;
        let space = followed(self.doc, space, &mut held).as_name()?;
        if &*self.doc.name_bytes(space)? != b"DeviceRGB" || channels.len() != 3 {
            return None;
        }
        let mut out = [0.0; 3];
        for (channel, stated) in out.iter_mut().zip(channels) {
            let mut held = None;
            *channel = share(followed(self.doc, stated, &mut held).as_number()?);
        }
        Some(out)
    }
}

const WHITE: [f64; 3] = [1.0; 3];

/// The field of view of a perspective that states none (Table 304's `/P`).
const FIELD_OF_VIEW: f64 = 90.0;

const BOX_SIDES: [(BoxSide, &[u8]); 4] = [
    (BoxSide::Width, b"W"),
    (BoxSide::Height, b"H"),
    (BoxSide::Shorter, b"Min"),
    (BoxSide::Longer, b"Max"),
];

/// A number that has to lie from nought to one, brought there.
fn share(stated: f64) -> f64 {
    stated.clamp(0.0, 1.0)
}
