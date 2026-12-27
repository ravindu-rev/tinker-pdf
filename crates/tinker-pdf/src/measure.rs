//! Measurement (ISO 32000-1 12.9): a page's viewports, and the measure that
//! says what a length inside one stands for.
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! A [`Viewport`] is a box of the page with a name and a [`Measure`].
//! [`RectilinearMeasure`] is a scale drawing's: two perpendicular axes, and
//! the [`NumberFormat`]s its lengths, areas, angles and slopes are written
//! in. [`GeoMeasure`] is a map's, whose places are the earth's. An image, a
//! form XObject and some annotations carry a measure without a viewport:
//! [`Measured`]. What a drawing measures is worked out by a [`Scale`], and
//! [`caption_dimension`] writes it on a dimension.
//!
//! Read as the file states it: an entry it leaves out, or states as something
//! its table does not allow, is `None` or empty, and nothing is defaulted.
//! Written by the functions here over a [`DocumentEditor`], each of which
//! changes the entries whose value differs from what the file states and
//! leaves every other as it stands: one with a key no table lists, one the
//! reader could not read, a dictionary something else shares.
//!
//! Source: ISO 32000-1 12.9 and its Tables 260 to 263. What PDF 2.0 and the
//! 1.7 extension before it add is in [`crate::geo`], with its own.

use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::{
    encode_text_string, limits, CosDocument, DeveloperExtension, Dict, DocumentEditor, Name,
    ObjRef, Object, Resolve,
};

use crate::copies::{followed, value, Copies};
use crate::geo::{self, GeoMeasure, PointData};
use crate::{Document, Page};

mod dimension;
mod scale;

pub use dimension::{caption_dimension, caption_dimensions, CaptionError, Captioned};
pub use scale::{Axes, Measurement, Scale, Unmeasured};

/// How many bytes one [`Page::viewports`] listing, or one
/// [`Document::measured`], may copy out of the document.
///
/// `MAX_ANNOTATION_BYTES`'s reason: `/VP` is read to
/// [`limits::MAX_ARRAY_LEN`] entries, every one of them may name the same
/// viewport or measure, and that may hold as many number formats again, or a
/// scale as long as the file, copied once per entry. The listing spends one
/// budget, charged before each copy, and what it cannot pay for reads as
/// absent **and says so**: [`Viewport::incomplete`].
///
/// A string costs its bytes before decoding, a name its bytes, a number of a
/// map's lists eight, and a measure and a number format their own sizes.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 MiB |
/// | Any other fixture here: a drawing's measure with a format for each of its six lists | under 8 KiB (estimate, not summed) |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **64 MiB** |
///
/// The three zeros are facts about what those paths write: none of them
/// writes a viewport or a measure.
///
/// A file is small in which many viewports share one name of a megabyte, and a listing of them is
/// not, so that the last of them is listed without it:
///
/// ```
/// # use tinker_pdf::measure::MAX_MEASURE_BYTES;
/// # use tinker_pdf::Document;
/// # let name = format!("\u{feff}{}", "x".repeat((1 << 20) - 3));
/// # let file = |viewports: usize| {
/// #     let listed = "4 0 R ".repeat(viewports);
/// #     format!(
/// #         "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
/// #          2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
/// #          3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9]\n\
/// #          /VP [{listed}] >>\nendobj\n\
/// #          4 0 obj\n<< /BBox [0 0 9 9] /Name ({name}) >>\nendobj\n\
/// #          trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF"
/// #     )
/// #     .into_bytes()
/// # };
/// let copies = MAX_MEASURE_BYTES / name.len();
/// let document = Document::open(file(copies + 1))?;
/// let viewports = document.page(0).ok_or("no page")?.viewports();
/// assert_eq!(viewports.len(), copies + 1);
/// assert!(viewports[..copies].iter().all(|one| one.name.is_some() && !one.incomplete));
/// assert!(viewports[copies].name.is_none() && viewports[copies].incomplete);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_MEASURE_BYTES: usize = 64 << 20;

/// A region of a page with a name and a measure of its own (12.9 Table 260).
///
/// Two drawings on one page, each with a scale of its own:
///
/// ```
/// # use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut detail = plan.clone();
/// detail.ratio = Some("1:10".to_string());
/// detail.x[0].factor /= 10.0;
/// let floor = Viewport::new([0.0, 144.0, 288.0, 288.0]).with_measure(plan).named("Floor");
/// let stair = Viewport::new([0.0, 0.0, 288.0, 144.0]).with_measure(detail).named("Stair");
/// assert!(floor.contains(20.0, 200.0) && !stair.contains(20.0, 200.0));
/// measure::add_viewport(&mut editor, 0, &floor)?;
/// measure::add_viewport(&mut editor, 0, &stair)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let names = document.page(0).ok_or("no page")?.viewports().into_iter().map(|one| one.name);
/// assert_eq!(names.flatten().collect::<Vec<_>>(), ["Floor", "Stair"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Viewport {
    /// `/BBox`, as stated: two opposite corners in default user space, the
    /// first the lower left of the **measuring** axes and the second their
    /// upper right. Their order therefore says how those axes are turned from
    /// the page's ([`Viewport::axes`]): `[0 100 200 0]` is a viewport whose `x`
    /// runs down the page and whose `y` runs to its right.
    pub bbox: [f64; 4],
    /// `/Name`: a title for a person to choose the viewport by.
    pub name: Option<String>,
    /// `/Measure`.
    pub measure: Option<Measure>,
    /// `/PtData`: a list of places beside a map.
    pub points: Option<PointData>,
    /// Whether something this viewport states was left unread because the
    /// listing had spent [`MAX_MEASURE_BYTES`]. What it would have filled
    /// reads `None`, or empty.
    pub incomplete: bool,
}

impl Viewport {
    /// A viewport over `bbox`, with no name and no measure.
    #[must_use]
    pub fn new(bbox: [f64; 4]) -> Viewport {
        Viewport {
            bbox,
            name: None,
            measure: None,
            points: None,
            incomplete: false,
        }
    }

    /// The same, measured by `measure`.
    #[must_use]
    pub fn with_measure(mut self, measure: impl Into<Measure>) -> Viewport {
        self.measure = Some(measure.into());
        self
    }

    /// The same, called `name`.
    #[must_use]
    pub fn named(mut self, name: &str) -> Viewport {
        self.name = Some(name.to_owned());
        self
    }

    /// Whether the point (`x`, `y`) of default user space lies in the box, its
    /// edges included.
    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        let [x0, y0, x1, y1] = self.bbox;
        x >= x0.min(x1) && x <= x0.max(x1) && y >= y0.min(y1) && y <= y0.max(y1)
    }

    /// The viewport `dict` describes, or `None` where it states no box.
    fn read<R: Resolve + ?Sized>(doc: &R, dict: &Dict, copies: &mut Copies) -> Option<Viewport> {
        let bbox = numbers(doc, dict, b"BBox")?;
        let refused = copies.refused();
        let name = copies.text(doc, dict, b"Name");
        let measured = Measured::read(doc, dict, Holder::Viewport, copies);
        Some(Viewport {
            bbox,
            name,
            measure: measured.measure,
            points: measured.points,
            incomplete: copies.refused() > refused,
        })
    }

    /// Writes into `dict`, which reads as `was`, what this states otherwise.
    fn restate(
        &self,
        editor: &DocumentEditor,
        dict: &mut Dict,
        was: Option<&Viewport>,
    ) -> Result<(), MeasureError> {
        if was.is_none_or(|was| was.bbox != self.bbox) {
            let bbox = reals("BBox", &self.bbox)?;
            let [x0, y0, x1, y1] = self.bbox;
            if x0 == x1 || y0 == y1 {
                return Err(invalid("BBox", Fault::OutOfRange));
            }
            dict.insert(editor.intern(b"BBox"), bbox);
        }
        if was.and_then(|was| was.name.as_ref()) != self.name.as_ref() {
            let key = editor.intern(b"Name");
            match &self.name {
                Some(name) => {
                    dict.insert(key, text(name));
                }
                None => remove(dict, key),
            }
        }
        let was = (
            was.and_then(|was| was.measure.as_ref()),
            was.and_then(|was| was.points.as_ref()),
        );
        let now = (self.measure.as_ref(), self.points.as_ref());
        restate_space(editor, dict, Holder::Viewport, was, now)
    }
}

/// What an object says of the space it shows on its own account: a line,
/// polyline or polygon annotation's `/Measure` (12.5.6.7 and 12.5.6.9), an
/// image's or a form XObject's `/Measure` and `/PtData`, and the `/GEO` of a
/// 3D or a rich media annotation.
///
/// A line that measures by a scale of its own, whatever that of its page is:
///
/// ```
/// # use tinker_pdf::measure::{self, Measured, NumberFormat, RectilinearMeasure};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let wall = annotate::add(&mut editor, 0, &Annotation::line((20.0, 20.0), (92.0, 20.0)))?;
/// let mut own = Measured::default();
/// own.measure = Some(plan.into());
/// measure::set_measured(&mut editor, wall, &own)?;
///
/// let document = Document::open(editor.save(&Default::default()))?;
/// let read = document.measured(wall).ok_or("no line")?;
/// let plan = read.measure.as_ref().and_then(|measure| measure.rectilinear());
/// assert_eq!(plan.and_then(|plan| plan.ratio.as_deref()), Some("1:100"));
/// let scale = document.page(0).ok_or("no page")?.scale_of(0)?;
/// assert_eq!(scale.distance(&[(20.0, 20.0), (92.0, 20.0)])?.text, "2.54 m");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Measured {
    /// `/Measure`, or `/GEO`.
    pub measure: Option<Measure>,
    /// `/PtData`, which an image and a form XObject may have.
    pub points: Option<PointData>,
    /// Whether something the object states was left unread because it asked
    /// for more than [`MAX_MEASURE_BYTES`].
    pub incomplete: bool,
}

impl Measured {
    /// What `dict`, which is `holder`'s, says of the space it shows.
    fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        holder: Holder,
        copies: &mut Copies,
    ) -> Measured {
        let refused = copies.refused();
        let mut held = None;
        let measure = value(doc, dict, holder.key().as_bytes(), &mut held)
            .and_then(Object::as_dict)
            .and_then(|measure| Measure::read(doc, measure, holder, copies));
        let mut held = None;
        let points = value(doc, dict, b"PtData", &mut held)
            .filter(|_| holder.lists_points())
            .and_then(Object::as_dict)
            .and_then(|points| PointData::read(doc, points, copies));
        Measured {
            measure,
            points,
            incomplete: copies.refused() > refused,
        }
    }
}

/// Which entries an object says what it measures by in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// A viewport: `/Measure`, with `/PtData` beside it.
    Viewport,
    /// An image or a form XObject: the same.
    XObject,
    /// An annotation: `/Measure`.
    Mark,
    /// A 3D or a rich media annotation, of the scene it shows: `/GEO`.
    Scene,
}

impl Holder {
    /// The kind of holder `dict` is the dictionary of.
    fn of<R: Resolve + ?Sized>(doc: &R, dict: &Dict) -> Holder {
        match name_of(doc, dict, b"Subtype").as_deref() {
            Some(b"Image" | b"Form") => Holder::XObject,
            Some(b"3D" | b"RichMedia") => Holder::Scene,
            Some(_) => Holder::Mark,
            None => Holder::Viewport,
        }
    }

    /// The key its measure is at.
    fn key(self) -> &'static str {
        match self {
            Holder::Viewport | Holder::XObject | Holder::Mark => "Measure",
            Holder::Scene => "GEO",
        }
    }

    /// Whether it may have a list of places beside its measure.
    fn lists_points(self) -> bool {
        matches!(self, Holder::Viewport | Holder::XObject)
    }
}

/// A measure dictionary (12.9 Table 261), by its `/Subtype`.
///
/// What the viewports of a page are of:
///
/// ```
/// # use tinker_pdf::measure::{self, Measure, NumberFormat, RectilinearMeasure, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, SystemKind};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let system = CoordinateSystem::from_code(SystemKind::Geographic, 4326);
/// # let places = vec![[60.0, 24.0], [61.0, 24.0], [61.0, 26.0], [60.0, 26.0]];
/// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
/// # let map = GeoMeasure::new(system, places, corners);
/// # let half = |y: f64| Viewport::new([0.0, y, 288.0, y + 144.0]);
/// # measure::add_viewport(&mut editor, 0, &half(0.0).with_measure(plan))?;
/// # measure::add_viewport(&mut editor, 0, &half(144.0).with_measure(map))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let of = |viewport: Viewport| match viewport.measure {
///     Some(Measure::Rectilinear(_)) => "a drawing at a scale",
///     Some(Measure::Geospatial(_)) => "a map",
///     _ => "a part of the page",
/// };
/// let told: Vec<&str> = document.pages()[0].viewports().into_iter().map(of).collect();
/// assert_eq!(told, ["a drawing at a scale", "a map"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Measure {
    /// `/RL`, and a dictionary that names no subtype: a scale drawing.
    Rectilinear(Box<RectilinearMeasure>),
    /// `/GEO` (PDF 2.0, and the 1.7 extension before it): a map.
    Geospatial(Box<GeoMeasure>),
    /// Another subtype, by its name: 12.9 leaves room for other kinds of
    /// coordinate system. Read, and left as it stands where it stands; not
    /// written anywhere else, since what its dictionary says is not known.
    Other(String),
}

impl From<RectilinearMeasure> for Measure {
    fn from(measure: RectilinearMeasure) -> Measure {
        Measure::Rectilinear(Box::new(measure))
    }
}

impl From<GeoMeasure> for Measure {
    fn from(measure: GeoMeasure) -> Measure {
        Measure::Geospatial(Box::new(measure))
    }
}

impl Measure {
    /// The scale drawing this is, when it is one.
    ///
    /// ```
    /// # use tinker_pdf::measure::{Measure, NumberFormat, RectilinearMeasure};
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// let measure = Measure::from(plan);
    /// assert_eq!(measure.rectilinear().and_then(|plan| plan.ratio.as_deref()), Some("1:100"));
    /// assert!(measure.geospatial().is_none(), "it is no map");
    /// ```
    #[must_use]
    pub fn rectilinear(&self) -> Option<&RectilinearMeasure> {
        match self {
            Measure::Rectilinear(measure) => Some(measure),
            _ => None,
        }
    }

    /// The map this is, when it is one.
    #[must_use]
    pub fn geospatial(&self) -> Option<&GeoMeasure> {
        match self {
            Measure::Geospatial(measure) => Some(measure),
            _ => None,
        }
    }

    fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        holder: Holder,
        copies: &mut Copies,
    ) -> Option<Measure> {
        let scene = holder == Holder::Scene;
        match (name_of(doc, dict, b"Subtype").as_deref(), scene) {
            // A scene's `/GEO` is a map whether it says so or not, and can be
            // nothing else.
            (Some(b"GEO"), _) | (None, true) => copies
                .charge(size_of::<GeoMeasure>())
                .then(|| GeoMeasure::read(doc, dict, scene, copies).into()),
            (Some(_), true) => None,
            // Table 261: the default is `/RL`.
            (None | Some(b"RL"), false) => copies
                .charge(size_of::<RectilinearMeasure>())
                .then(|| RectilinearMeasure::read(doc, dict, copies).into()),
            (Some(_), false) => copies.name(doc, dict, b"Subtype").map(Measure::Other),
        }
    }

    /// The dictionary that says this of what `holder` shows: `standing`, which
    /// reads as `was`, with what differs written into it, or a new one where
    /// that is no measure or one of another kind.
    fn over(
        &self,
        editor: &DocumentEditor,
        holder: Holder,
        was: Option<&Measure>,
        standing: Option<&Dict>,
    ) -> Result<Dict, MeasureError> {
        let scene = holder == Holder::Scene;
        match (self, was, standing) {
            (Measure::Geospatial(now), Some(Measure::Geospatial(was)), Some(standing)) => {
                now.dictionary(editor, scene, Some((was, standing)))
            }
            (Measure::Geospatial(now), ..) => now.dictionary(editor, scene, None),
            // A scene's place on the earth is all its `/GEO` can state.
            _ if scene => Err(invalid("Subtype", Fault::NotAllowed)),
            (Measure::Rectilinear(now), Some(Measure::Rectilinear(was)), Some(standing)) => {
                restated(
                    editor,
                    standing.clone(),
                    &was.entries(editor),
                    now.entries(editor),
                )
            }
            (Measure::Rectilinear(now), ..) => {
                let new = typed(editor, b"Measure", Some(b"RL"));
                restated(editor, new, &[], now.entries(editor))
            }
            (Measure::Other(_), ..) => Err(invalid("Subtype", Fault::NotAllowed)),
        }
    }
}

/// A scale drawing's measure (12.9 Table 262): what a unit of user space
/// stands for along each axis, and how a length, an area, an angle and a slope
/// are written.
///
/// A list of formats is empty where the dictionary has none, and where it has
/// one holding something that is no number format: that is not a list shorter
/// by one, since each format goes on from what the one before it left.
///
/// A plan in feet and inches, a quarter of an inch to the foot:
///
/// ```
/// # use tinker_pdf::measure::{Axes, FractionStyle, NumberFormat, RectilinearMeasure, Scale};
/// // A point is a 72nd of an inch, and stands for an 18th of a foot.
/// let inches = NumberFormat::new("in", 12.0).with_fraction(FractionStyle::Fraction, 8);
/// let feet = |factor: f64| vec![NumberFormat::new("ft", factor), inches.clone()];
/// let area = vec![NumberFormat::new("sq ft", 1.0)];
/// let mut plan = RectilinearMeasure::new("1/4 in = 1 ft", feet(1.0 / 18.0), feet(1.0), area);
/// plan.angle = vec![NumberFormat::new("deg", 1.0)];
///
/// let scale = Scale::new(plan, Axes::Upright);
/// let wall = scale.distance(&[(0.0, 0.0), (190.0, 0.0)])?;
/// assert_eq!(wall.text, "10 ft 6 5/8 in");
/// let corner = scale.angle((100.0, 0.0), (0.0, 0.0), (0.0, 100.0))?;
/// assert_eq!(corner.text, "90 deg");
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct RectilinearMeasure {
    /// `/R`: the scale, for a person to read, as `1/4 in = 1 ft`. Required.
    pub ratio: Option<String>,
    /// `/X`: a change along `x`, and along `y` too where [`Self::y`] is empty.
    /// The first format's factor turns units of user space into its unit.
    /// Required.
    pub x: Vec<NumberFormat>,
    /// `/Y`: a change along `y`, where it has a scale or a unit of its own.
    pub y: Vec<NumberFormat>,
    /// `/D`: a distance in any direction. The first format's factor turns the
    /// unit of the first in [`Self::x`] into its own. Required.
    pub distance: Vec<NumberFormat>,
    /// `/A`: an area. The first format's factor turns the square of the unit
    /// of the first in [`Self::x`] into its own. Required.
    pub area: Vec<NumberFormat>,
    /// `/T`: an angle. The first format's factor turns degrees into its unit.
    pub angle: Vec<NumberFormat>,
    /// `/S`: the slope of a line. The first format's factor turns the unit of
    /// the first in [`Self::y`] over that of the first in [`Self::x`] into its
    /// own.
    pub slope: Vec<NumberFormat>,
    /// `/O`: where the measuring axes start, in default user space; the
    /// viewport's first corner where it is not stated.
    pub origin: Option<[f64; 2]>,
    /// `/CYX`: what turns the largest unit along `y` into the largest along
    /// `x`. A drawing whose axes differ has no distance, area or angle
    /// without it.
    pub y_to_x: Option<f64>,
}

impl RectilinearMeasure {
    /// A drawing at the scale `ratio` describes, whose lengths along both axes
    /// are written by `x`, its distances by `distance` and its areas by
    /// `area`: the four entries the table requires.
    #[must_use]
    pub fn new(
        ratio: &str,
        x: Vec<NumberFormat>,
        distance: Vec<NumberFormat>,
        area: Vec<NumberFormat>,
    ) -> RectilinearMeasure {
        RectilinearMeasure {
            ratio: Some(ratio.to_owned()),
            x,
            distance,
            area,
            ..RectilinearMeasure::default()
        }
    }

    fn read<R: Resolve + ?Sized>(doc: &R, dict: &Dict, copies: &mut Copies) -> RectilinearMeasure {
        let ratio = copies.text(doc, dict, b"R");
        let mut formats = |key: &[u8]| NumberFormat::list(doc, dict, key, copies);
        RectilinearMeasure {
            ratio,
            x: formats(b"X"),
            y: formats(b"Y"),
            distance: formats(b"D"),
            area: formats(b"A"),
            angle: formats(b"T"),
            slope: formats(b"S"),
            origin: numbers(doc, dict, b"O"),
            y_to_x: number(doc, dict, b"CYX"),
        }
    }

    fn entries(&self, editor: &DocumentEditor) -> Vec<Entry> {
        let ratio = self.ratio.as_deref().map(text);
        let mut out = vec![("R", ratio.ok_or_else(|| invalid("R", Fault::Missing)))];
        for (key, list, required) in [
            ("X", &self.x, true),
            ("Y", &self.y, false),
            ("D", &self.distance, true),
            ("A", &self.area, true),
            ("T", &self.angle, false),
            ("S", &self.slope, false),
        ] {
            if !list.is_empty() {
                let formats = list
                    .iter()
                    .map(|format| format.dictionary(editor).map(Object::Dict))
                    .collect::<Result<Vec<Object>, MeasureError>>();
                out.push((key, formats.map(Object::Array)));
            } else if required {
                out.push((key, Err(invalid(key, Fault::Missing))));
            }
        }
        if let Some(origin) = &self.origin {
            out.push(("O", reals("O", origin)));
        }
        if let Some(factor) = self.y_to_x {
            out.push(("CYX", real("CYX", factor)));
        }
        out
    }
}

/// How one unit of a measurement is converted and written (12.9 Table 263).
///
/// A measurement goes through a list of these, the largest unit first: the
/// whole part of the value in the first unit is written, what is left is
/// converted to the next, and the last writes its fraction by
/// [`Self::fraction`], [`Self::precision`] and [`Self::exact`], which mean
/// nothing in any other.
///
/// A length in kilometres and metres, as it is written where a comma marks the decimals:
///
/// ```
/// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale};
/// let mut metres = NumberFormat::new("m", 1000.0);
/// metres.decimal_mark = Some(",".to_string());
/// metres.precision = Some(10);
/// let length = |factor: f64| vec![NumberFormat::new("km", factor), metres.clone()];
/// let area = vec![NumberFormat::new("km²", 1.0)];
/// let map = RectilinearMeasure::new("1 pt = 10 m", length(0.01), length(1.0), area);
/// let way = Scale::new(map, Axes::Upright).distance(&[(0.0, 0.0), (123.45, 0.0)])?;
/// assert_eq!(way.text, "1 km 234,5 m");
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct NumberFormat {
    /// `/U`: the unit's label, as `ft`.
    pub unit: String,
    /// `/C`: what the fraction the format before this one left is multiplied
    /// by to be in this unit; for the first of a list, what the measure's own
    /// entry says ([`RectilinearMeasure`]).
    pub factor: f64,
    /// `/F`: how the last unit's fraction is written; as a decimal where it is
    /// not stated.
    pub fraction: Option<FractionStyle>,
    /// `/D`: how fine that fraction is. A decimal's is a multiple of ten, and
    /// 100 where it is not stated, for two decimal digits; a fraction's is its
    /// denominator, 16.
    pub precision: Option<i64>,
    /// `/FD`: whether a decimal keeps its low-order zeros, and a fraction its
    /// denominator unreduced; not kept where it is not stated.
    pub exact: Option<bool>,
    /// `/RT`: what separates thousands: a comma where it is not stated, and
    /// nothing where it is empty.
    pub thousands: Option<String>,
    /// `/RD`: the decimal mark: a full stop where it is not stated or empty.
    pub decimal_mark: Option<String>,
    /// `/PS`: what stands before the label; a space where it is not stated.
    pub before_unit: Option<String>,
    /// `/SS`: what stands after the label; a space where it is not stated.
    pub after_unit: Option<String>,
    /// `/O`: which side of the number the label stands on; after it where it
    /// is not stated.
    pub unit_place: Option<UnitPlace>,
}

/// How a number format writes a fraction (Table 263's `/F`).
///
/// ```
/// # use tinker_pdf::measure::{Axes, FractionStyle, NumberFormat, RectilinearMeasure, Scale};
/// // One length, written in each of the ways there are.
/// let written = |style: FractionStyle, precision: i64| {
///     let inches = |factor| vec![NumberFormat::new("in", factor).with_fraction(style, precision)];
///     let plan = RectilinearMeasure::new("1:1", inches(1.0 / 72.0), inches(1.0), inches(1.0));
///     Scale::new(plan, Axes::Upright).distance(&[(0.0, 0.0), (189.0, 0.0)]).map(|one| one.text)
/// };
/// assert_eq!(written(FractionStyle::Decimal, 1000)?, "2.625 in");
/// assert_eq!(written(FractionStyle::Fraction, 8)?, "2 5/8 in");
/// assert_eq!(written(FractionStyle::Round, 1)?, "3 in");
/// assert_eq!(written(FractionStyle::Truncate, 1)?, "2 in");
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FractionStyle {
    /// `/D`: as a decimal.
    Decimal,
    /// `/F`: as a fraction, `5/8`.
    Fraction,
    /// `/R`: not at all; the value is rounded to the nearest whole unit.
    Round,
    /// `/T`: not at all; the value is cut to whole units.
    Truncate,
}

/// Which side of a number its unit's label stands on (Table 263's `/O`).
///
/// ```
/// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale, UnitPlace};
/// // A chart along which a sum is read, whose sign stands before it.
/// let mut sum = NumberFormat::new("$", 10.0);
/// sum.unit_place = Some(UnitPlace::Before);
/// (sum.before_unit, sum.after_unit) = (Some(String::new()), Some(String::new()));
/// let formats = || vec![sum.clone()];
/// let chart = RectilinearMeasure::new("1 pt = $10", formats(), formats(), formats());
/// let grown = Scale::new(chart, Axes::Upright).change_in_x((20.0, 0.0), (145.0, 0.0))?;
/// assert_eq!(grown.text, "$1,250");
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnitPlace {
    /// `/S`: after the number.
    After,
    /// `/P`: before it.
    Before,
}

const FRACTION_STYLES: [(FractionStyle, &[u8]); 4] = [
    (FractionStyle::Decimal, b"D"),
    (FractionStyle::Fraction, b"F"),
    (FractionStyle::Round, b"R"),
    (FractionStyle::Truncate, b"T"),
];

const UNIT_PLACES: [(UnitPlace, &[u8]); 2] = [(UnitPlace::After, b"S"), (UnitPlace::Before, b"P")];

impl NumberFormat {
    /// The unit `unit`, reached by multiplying by `factor`, everything else
    /// left to its default.
    #[must_use]
    pub fn new(unit: &str, factor: f64) -> NumberFormat {
        NumberFormat {
            unit: unit.to_owned(),
            factor,
            fraction: None,
            precision: None,
            exact: None,
            thousands: None,
            decimal_mark: None,
            before_unit: None,
            after_unit: None,
            unit_place: None,
        }
    }

    /// The same, its fraction written as `style` says and as finely as
    /// `precision` says.
    ///
    /// ```
    /// # use tinker_pdf::measure::{Axes, FractionStyle, NumberFormat, RectilinearMeasure, Scale};
    /// // A board, which nobody saws finer than an eighth of an inch.
    /// let inches = NumberFormat::new("in", 1.0).with_fraction(FractionStyle::Fraction, 8);
    /// let mut points = inches.clone();
    /// points.factor /= 72.0;
    /// let drawing = RectilinearMeasure::new("1:1", vec![points], vec![inches], vec![]);
    /// let board = Scale::new(drawing, Axes::Upright).distance(&[(0.0, 0.0), (190.0, 0.0)])?;
    /// assert_eq!(board.text, "2 5/8 in");
    /// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
    /// ```
    #[must_use]
    pub fn with_fraction(mut self, style: FractionStyle, precision: i64) -> NumberFormat {
        self.fraction = Some(style);
        self.precision = Some(precision);
        self
    }

    /// The formats `dict` lists at `key`: none where one of them is no number
    /// format, or could not be paid for.
    fn list<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        key: &[u8],
        copies: &mut Copies,
    ) -> Vec<NumberFormat> {
        let mut held = None;
        let Some(listed) = value(doc, dict, key, &mut held).and_then(Object::as_array) else {
            return Vec::new();
        };
        listed
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .map(|format| {
                if !copies.charge(size_of::<NumberFormat>()) {
                    return None;
                }
                let mut held = None;
                let format = followed(doc, format, &mut held).as_dict()?;
                NumberFormat::read(doc, format, copies)
            })
            .collect::<Option<Vec<NumberFormat>>>()
            .unwrap_or_default()
    }

    /// `None` without the two entries the table requires.
    fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        copies: &mut Copies,
    ) -> Option<NumberFormat> {
        let (mut held_precision, mut held_exact) = (None, None);
        Some(NumberFormat {
            factor: number(doc, dict, b"C")?,
            unit: copies.text(doc, dict, b"U")?,
            fraction: one_of(doc, dict, b"F", &FRACTION_STYLES),
            precision: value(doc, dict, b"D", &mut held_precision).and_then(Object::as_int),
            exact: value(doc, dict, b"FD", &mut held_exact).and_then(Object::as_bool),
            thousands: copies.text(doc, dict, b"RT"),
            decimal_mark: copies.text(doc, dict, b"RD"),
            before_unit: copies.text(doc, dict, b"PS"),
            after_unit: copies.text(doc, dict, b"SS"),
            unit_place: one_of(doc, dict, b"O", &UNIT_PLACES),
        })
    }

    fn dictionary(&self, editor: &DocumentEditor) -> Result<Dict, MeasureError> {
        let mut out: Vec<Entry> = vec![("U", Ok(text(&self.unit))), ("C", real("C", self.factor))];
        if let Some(style) = self.fraction {
            out.push(("F", Ok(spelled(editor, style, &FRACTION_STYLES))));
        }
        if let Some(precision) = self.precision {
            // Table 263: positive, and a multiple of ten for a decimal, which
            // is what a format naming no style writes.
            let decimal = matches!(self.fraction, None | Some(FractionStyle::Decimal));
            let stated = if precision < 1 || (decimal && precision % 10 != 0) {
                Err(invalid("D", Fault::OutOfRange))
            } else {
                Ok(Object::Int(precision))
            };
            out.push(("D", stated));
        }
        if let Some(exact) = self.exact {
            out.push(("FD", Ok(Object::Bool(exact))));
        }
        for (key, stated) in [
            ("RT", &self.thousands),
            ("RD", &self.decimal_mark),
            ("PS", &self.before_unit),
            ("SS", &self.after_unit),
        ] {
            if let Some(stated) = stated {
                out.push((key, Ok(text(stated))));
            }
        }
        if let Some(place) = self.unit_place {
            out.push(("O", Ok(spelled(editor, place, &UNIT_PLACES))));
        }
        restated(editor, typed(editor, b"NumberFormat", None), &[], out)
    }
}

/// Why a viewport or a measure was not written. The document is as it was.
///
/// ```
/// # use tinker_pdf::measure::{self, Fault, MeasureError, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let page = Viewport::new([0.0, 0.0, 288.0, 288.0]);
/// assert_eq!(measure::add_viewport(&mut editor, 3, &page), Err(MeasureError::NoPage));
/// assert_eq!(measure::remove_viewport(&mut editor, 0, 0), Err(MeasureError::NoViewport));
/// // A box that has no height.
/// let flat = measure::add_viewport(&mut editor, 0, &Viewport::new([0.0, 5.0, 288.0, 5.0]));
/// assert_eq!(flat, Err(MeasureError::Invalid { key: "BBox", fault: Fault::OutOfRange }));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MeasureError {
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoPage,
    /// [`Page::viewports`] lists no viewport at that place.
    ///
    /// Remedy: name a viewport that `Page::viewports` lists.
    NoViewport,
    /// The reference names neither a dictionary nor a stream, or a stream
    /// whose data cannot be read.
    ///
    /// Remedy: name the object of a measure that the document has.
    NoObject,
    /// What was given was itself read incompletely ([`Viewport::incomplete`],
    /// [`Measured::incomplete`]), so writing it would take away what the
    /// reader left out. A caller that means to does so by clearing the flag.
    ///
    /// Remedy: clear the flag, where what was left out may go, or change the
    /// entry by itself with `DocumentEditor::set_entry`.
    Incomplete,
    /// An entry's value is one its table does not allow.
    Invalid {
        /// The entry's key, as the table names it.
        key: &'static str,
        /// What is wrong with it.
        fault: Fault,
    },
}

/// What is wrong with a value [`MeasureError::Invalid`] names.
///
/// ```
/// # use tinker_pdf::measure::{
/// #     self, Fault, MeasureError, NumberFormat, RectilinearMeasure, Viewport,
/// # };
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // A scale that does not say how a distance is written.
/// let page = Viewport::new([0.0, 0.0, 288.0, 288.0]);
/// let mut silent = plan;
/// silent.distance.clear();
/// let refused = measure::add_viewport(&mut editor, 0, &page.with_measure(silent));
/// assert_eq!(refused, Err(MeasureError::Invalid { key: "D", fault: Fault::Missing }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fault {
    /// The table requires the entry, and nothing was given for it.
    ///
    /// Remedy: give the entry.
    Missing,
    /// A number that is infinite or not a number, which no file can state.
    ///
    /// Remedy: give a finite number.
    NotFinite,
    /// A number the entry has no meaning for: a box of no area, a precision
    /// that is no part of a unit, a position outside the unit square.
    ///
    /// Remedy: give a value that the entry's table allows.
    OutOfRange,
    /// A name the table does not define, or an entry the object has none of.
    ///
    /// Remedy: give a name that the entry's table lists, or leave the entry
    /// out.
    NotAllowed,
    /// Text that an ASCII string cannot hold.
    ///
    /// Remedy: write the text in letters of ASCII.
    NotAscii,
    /// A list that does not go with what it stands beside: positions that are
    /// not one a place, points of another number of coordinates than the space
    /// they are in or the names that say what each is.
    ///
    /// Remedy: give as many of the one as there are of the other.
    Mismatched,
    /// An entry a later version of PDF brought than the document declares.
    ///
    /// Remedy: save the document as the version that has the entry, or leave it
    /// out.
    Later,
}

impl core::fmt::Display for MeasureError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            MeasureError::NoPage => f.write_str("the document has no such page"),
            MeasureError::NoViewport => f.write_str("the page has no such viewport"),
            MeasureError::NoObject => f.write_str("the reference names no dictionary or stream"),
            MeasureError::Incomplete => {
                f.write_str("what was given had been read incompletely, and would lose the rest")
            }
            MeasureError::Invalid { key, fault } => {
                let what = match fault {
                    Fault::Missing => "is required and was not given",
                    Fault::NotFinite => "holds a number that is not finite",
                    Fault::OutOfRange => "holds a number it has no meaning for",
                    Fault::NotAllowed => "is not one its table defines",
                    Fault::NotAscii => "holds text that is not ASCII",
                    Fault::Mismatched => "does not go with what it stands beside",
                    Fault::Later => "came with a later version of PDF",
                };
                write!(f, "/{key} {what}")
            }
        }
    }
}

impl std::error::Error for MeasureError {}

impl Page {
    /// The page's `/VP`: its viewports, in the array's order, which is the
    /// order they are drawn in (12.9).
    ///
    /// An entry that is not a dictionary, or states no box, is a region of
    /// nothing and is not listed. Empty where the page has none; the entry is
    /// the page's own and no `/Pages` node's.
    ///
    /// ```
    /// # use tinker_pdf::measure::{self, Viewport};
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(288.0, 288.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # for name in ["Floor", "Stair"] {
    /// #     let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).named(name);
    /// #     measure::add_viewport(&mut editor, 0, &whole)?;
    /// # }
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // The drawings of a page, for somebody to choose one by its name.
    /// let viewports = document.page(0).ok_or("no page")?.viewports();
    /// let stair = viewports.iter().position(|one| one.name.as_deref() == Some("Stair"));
    /// assert_eq!((viewports.len(), stair), (2, Some(1)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn viewports(&self) -> Vec<Viewport> {
        let doc = &*self.doc;
        let Ok(object) = doc.get(self.inner.reference) else {
            return Vec::new();
        };
        let mut held = None;
        let Some(listed) = object
            .as_dict()
            .and_then(|page| value(doc, page, b"VP", &mut held))
            .and_then(Object::as_array)
        else {
            return Vec::new();
        };
        let mut copies = copies_of(doc);
        listed
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .filter_map(|entry| {
                let mut held = None;
                let entry = followed(doc, entry, &mut held).as_dict()?;
                Viewport::read(doc, entry, &mut copies)
            })
            .collect()
    }

    /// The viewport a measurement at (`x`, `y`) of default user space goes by:
    /// of those holding the point, the last in the array, since a later one is
    /// drawn over an earlier (12.9). A measurement of several points goes by
    /// its first point's.
    ///
    /// ```
    /// # use tinker_pdf::measure::{self, Viewport};
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(288.0, 288.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).named("Site");
    /// # let inset = Viewport::new([200.0, 200.0, 288.0, 288.0]).named("Detail");
    /// # measure::add_viewport(&mut editor, 0, &whole)?;
    /// # measure::add_viewport(&mut editor, 0, &inset)?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // A site that covers the page, and a detail of it in its corner, drawn over it.
    /// let page = document.page(0).ok_or("no page")?;
    /// let name = |x: f64, y: f64| page.viewport_at(x, y).and_then(|one| one.name);
    /// assert_eq!(name(50.0, 50.0).as_deref(), Some("Site"));
    /// assert_eq!(name(250.0, 250.0).as_deref(), Some("Detail"));
    /// assert_eq!(name(400.0, 50.0), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn viewport_at(&self, x: f64, y: f64) -> Option<Viewport> {
        let mut viewports = self.viewports();
        let at = viewports
            .iter()
            .rposition(|viewport| viewport.contains(x, y))?;
        Some(viewports.swap_remove(at))
    }
}

impl Document {
    /// What the object `holder` names says of the space it shows on its own
    /// account: an image, a form XObject or an annotation.
    ///
    /// `None` for a reference that names no dictionary or stream; an object
    /// that states no measure reads as an empty [`Measured`].
    ///
    /// ```
    /// # use tinker_pdf::measure::{self, Measured, NumberFormat, RectilinearMeasure};
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(288.0, 288.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let [wall, door] = [20.0, 40.0].map(|y| Annotation::line((20.0, y), (92.0, y)));
    /// # let wall = annotate::add(&mut editor, 0, &wall)?;
    /// # let door = annotate::add(&mut editor, 0, &door)?;
    /// # let mut own = Measured::default();
    /// # own.measure = Some(plan.into());
    /// # measure::set_measured(&mut editor, wall, &own)?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // Which of two lines has a scale of its own.
    /// let has_one = |line| document.measured(line).is_some_and(|line| line.measure.is_some());
    /// assert!(has_one(wall) && !has_one(door));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn measured(&self, holder: ObjRef) -> Option<Measured> {
        let doc = self.inner.as_ref();
        let object = doc.get(holder).ok()?;
        let dict = object.as_dict()?;
        let mut copies = copies_of(doc);
        Some(Measured::read(
            doc,
            dict,
            Holder::of(doc, dict),
            &mut copies,
        ))
    }
}

/// What one listing of `doc`'s measures may copy.
fn copies_of(doc: &CosDocument) -> Copies {
    Copies::new(crate::limits::of(doc).reading.max_measure_bytes)
}

/// Adds `viewport` to page `page`, over every one it has, and says its place in
/// [`Page::viewports`].
///
/// A page that is a drawing at a scale says so from now on:
///
/// ```
/// # use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).with_measure(plan);
/// assert_eq!(measure::add_viewport(&mut editor, 0, &whole)?, 0);
/// let document = Document::open(editor.save(&Default::default()))?;
/// let scale = document.page(0).ok_or("no page")?.scale_at(100.0, 100.0)?;
/// assert_eq!(scale.distance(&[(0.0, 0.0), (288.0, 0.0)])?.text, "10.16 m");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`MeasureError`] says, with nothing written.
pub fn add_viewport(
    editor: &mut DocumentEditor,
    page: u32,
    viewport: &Viewport,
) -> Result<usize, MeasureError> {
    let _entry = editor.enter("measure::add_viewport");
    whole(viewport.incomplete)?;
    let (reference, mut dict) = page_dict(editor, page)?;
    let mut entries = listed(editor, &dict);
    let at = places(editor, &entries).count();
    let mut entry = typed(editor, b"Viewport", None);
    viewport.restate(editor, &mut entry, None)?;
    entries.push(Object::Dict(entry));
    dict.insert(editor.intern(b"VP"), Object::Array(entries));
    editor.put_stated(reference, Object::Dict(dict));
    let now = (viewport.measure.as_ref(), viewport.points.as_ref());
    declare(editor, (None, None), now);
    Ok(at)
}

/// Makes the viewport [`Page::viewports`] lists at `at` on page `page` what
/// `viewport` says.
///
/// Only the entries that differ from the file's change, and only this page's
/// viewport: a dictionary other pages share stays as they have it, and this
/// page gets one of its own.
///
/// ```
/// # use tinker_pdf::measure::{self, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).named("Plan");
/// # measure::add_viewport(&mut editor, 0, &whole)?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// # let mut editor = document.editor();
/// let mut plan = document.page(0).ok_or("no page")?.viewports().remove(0);
/// plan.name = Some("Ground floor".to_string());
/// measure::set_viewport(&mut editor, 0, 0, &plan)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// assert_eq!(document.page(0).ok_or("no page")?.viewports(), [plan]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`MeasureError`] says, with nothing written. An entry the file states
/// wrongly and `viewport` leaves as it was read is not one of them.
pub fn set_viewport(
    editor: &mut DocumentEditor,
    page: u32,
    at: usize,
    viewport: &Viewport,
) -> Result<(), MeasureError> {
    let _entry = editor.enter("measure::set_viewport");
    whole(viewport.incomplete)?;
    let (reference, mut dict) = page_dict(editor, page)?;
    let mut entries = listed(editor, &dict);
    let place = places(editor, &entries).nth(at);
    let slot = place
        .and_then(|place| entries.get_mut(place))
        .ok_or(MeasureError::NoViewport)?;
    let mut held = None;
    let mut entry = followed(editor, slot, &mut held)
        .as_dict()
        .ok_or(MeasureError::NoViewport)?
        .clone();
    let was = Viewport::read(editor, &entry, &mut copies_of(editor.document()));
    if was.as_ref() == Some(viewport) {
        return Ok(());
    }
    viewport.restate(editor, &mut entry, was.as_ref())?;
    *slot = Object::Dict(entry);
    dict.insert(editor.intern(b"VP"), Object::Array(entries));
    editor.put_stated(reference, Object::Dict(dict));
    let was = was.as_ref();
    let stood = (
        was.and_then(|was| was.measure.as_ref()),
        was.and_then(|was| was.points.as_ref()),
    );
    let now = (viewport.measure.as_ref(), viewport.points.as_ref());
    declare(editor, stood, now);
    Ok(())
}

/// Takes the viewport [`Page::viewports`] lists at `at` off page `page`, and
/// the page's `/VP` with its last entry.
///
/// ```
/// # use tinker_pdf::measure::{self, Viewport};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).named("Plan");
/// # measure::add_viewport(&mut editor, 0, &whole)?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// # let mut editor = document.editor();
/// // A page that was drawn at no scale after all.
/// for _ in document.page(0).ok_or("no page")?.viewports() {
///     measure::remove_viewport(&mut editor, 0, 0)?;
/// }
/// let document = Document::open(editor.save(&Default::default()))?;
/// assert!(document.page(0).ok_or("no page")?.viewports().is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`MeasureError::NoPage`] and [`MeasureError::NoViewport`], with nothing
/// written.
pub fn remove_viewport(
    editor: &mut DocumentEditor,
    page: u32,
    at: usize,
) -> Result<(), MeasureError> {
    let _entry = editor.enter("measure::remove_viewport");
    let (reference, mut dict) = page_dict(editor, page)?;
    let mut entries = listed(editor, &dict);
    let place = places(editor, &entries)
        .nth(at)
        .ok_or(MeasureError::NoViewport)?;
    entries.remove(place);
    let key = editor.intern(b"VP");
    if entries.is_empty() {
        remove(&mut dict, key);
    } else {
        dict.insert(key, Object::Array(entries));
    }
    editor.put_stated(reference, Object::Dict(dict));
    Ok(())
}

/// Makes what the object `holder` names says of the space it shows what
/// `measured` says, as [`Document::measured`] reads it: the entries that
/// differ, and no other.
///
/// A drawing whose scale was given wrong is one to fifty:
///
/// ```
/// # use tinker_pdf::measure::{self, Measured, NumberFormat, RectilinearMeasure};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let wall = annotate::add(&mut editor, 0, &Annotation::line((20.0, 20.0), (92.0, 20.0)))?;
/// # let mut own = Measured::default();
/// # own.measure = Some(plan.clone().into());
/// # measure::set_measured(&mut editor, wall, &own)?;
/// let mut halved = plan;
/// halved.ratio = Some("1:50".to_string());
/// halved.x[0].factor /= 2.0;
/// own.measure = Some(halved.into());
/// measure::set_measured(&mut editor, wall, &own)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let scale = document.page(0).ok_or("no page")?.scale_of(0)?;
/// assert_eq!(scale.distance(&[(20.0, 20.0), (92.0, 20.0)])?.text, "1.27 m");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`MeasureError`] says, with nothing written. An entry the file states
/// wrongly and `measured` leaves as it was read is not one of them.
pub fn set_measured(
    editor: &mut DocumentEditor,
    holder: ObjRef,
    measured: &Measured,
) -> Result<(), MeasureError> {
    let _entry = editor.enter("measure::set_measured");
    whole(measured.incomplete)?;
    let mut dict = editor
        .get(holder)
        .as_ref()
        .and_then(Object::as_dict)
        .ok_or(MeasureError::NoObject)?
        .clone();
    let kind = Holder::of(editor, &dict);
    let was = Measured::read(editor, &dict, kind, &mut copies_of(editor.document()));
    if was == *measured {
        return Ok(());
    }
    let stood = (was.measure.as_ref(), was.points.as_ref());
    let now = (measured.measure.as_ref(), measured.points.as_ref());
    restate_space(editor, &mut dict, kind, stood, now)?;
    if !editor.put_dict_stated(holder, dict) {
        return Err(MeasureError::NoObject);
    }
    declare(editor, stood, now);
    Ok(())
}

/// Declares the extension a map came to PDF 1.7 with, where one is among
/// `now` that `was` had not and the document is not one of PDF 2.0, whose own
/// it is.
fn declare(editor: &mut DocumentEditor, was: Space<'_>, now: Space<'_>) {
    let map = |measure: Option<&Measure>| measure.is_some_and(|m| m.geospatial().is_some());
    let new = (was.0 != now.0 && map(now.0)) || (was.1 != now.1 && now.1.is_some());
    if new && editor.declared_version() < geo::VERSION {
        let (prefix, base, level) = geo::EXTENSION;
        editor.declare_extension(&DeveloperExtension::new(prefix, base, level));
    }
}

/// Refuses a value that was read incompletely.
fn whole(incomplete: bool) -> Result<(), MeasureError> {
    if incomplete {
        return Err(MeasureError::Incomplete);
    }
    Ok(())
}

/// Page `page`'s dictionary as the editor has it, and its reference.
fn page_dict(editor: &DocumentEditor, page: u32) -> Result<(ObjRef, Dict), MeasureError> {
    let reference = editor.page_ref(page).ok_or(MeasureError::NoPage)?;
    match editor.get(reference) {
        Some(Object::Dict(dict)) => Ok((reference, dict)),
        _ => Err(MeasureError::NoPage),
    }
}

/// The entries of `page`'s `/VP` as the array holds them, none followed.
fn listed(editor: &DocumentEditor, page: &Dict) -> Vec<Object> {
    let mut held = None;
    value(editor, page, b"VP", &mut held)
        .and_then(Object::as_array)
        .map(<[Object]>::to_vec)
        .unwrap_or_default()
}

/// Where in `entries` each viewport [`Page::viewports`] lists is.
fn places<'e>(
    editor: &'e DocumentEditor,
    entries: &'e [Object],
) -> impl Iterator<Item = usize> + 'e {
    entries
        .iter()
        .take(limits::MAX_ARRAY_LEN)
        .enumerate()
        .filter_map(|(place, entry)| {
            let mut held = None;
            let entry = followed(editor, entry, &mut held).as_dict()?;
            numbers::<_, 4>(editor, entry, b"BBox").map(|_| place)
        })
}

/// A holder's measure and its list of places.
type Space<'m> = (Option<&'m Measure>, Option<&'m PointData>);

/// Makes what `dict`, which is `holder`'s and reads as `was`, says of the
/// space it shows say `now`.
fn restate_space(
    editor: &DocumentEditor,
    dict: &mut Dict,
    holder: Holder,
    was: Space<'_>,
    now: Space<'_>,
) -> Result<(), MeasureError> {
    if was.0 != now.0 {
        let key = holder.key();
        let stated = now
            .0
            .map(|now| {
                if holder == Holder::Scene && editor.declared_version() < geo::VERSION {
                    return Err(invalid(key, Fault::Later));
                }
                let mut held = None;
                let standing =
                    value(editor, dict, key.as_bytes(), &mut held).and_then(Object::as_dict);
                now.over(editor, holder, was.0, standing)
            })
            .transpose()?;
        restate(editor, dict, key, stated);
    }
    if was.1 != now.1 {
        let stated = now
            .1
            .map(|now| {
                if !holder.lists_points() {
                    return Err(invalid("PtData", Fault::NotAllowed));
                }
                if holder == Holder::Viewport && editor.declared_version() < geo::VERSION {
                    return Err(invalid("PtData", Fault::Later));
                }
                let mut held = None;
                let standing = value(editor, dict, b"PtData", &mut held).and_then(Object::as_dict);
                now.dictionary(editor, was.1.zip(standing))
            })
            .transpose()?;
        restate(editor, dict, "PtData", stated);
    }
    Ok(())
}

/// Makes `dict`'s entry at `key` the dictionary `stated`, or takes it out.
fn restate(editor: &DocumentEditor, dict: &mut Dict, key: &str, stated: Option<Dict>) {
    let key = editor.intern(key.as_bytes());
    match stated {
        Some(stated) => {
            dict.insert(key, Object::Dict(stated));
        }
        None => remove(dict, key),
    }
}

/// What an entry of a dictionary is written as under its key, or what its
/// table does not allow of it.
pub(crate) type Entry = (&'static str, Result<Object, MeasureError>);

/// `dict`, whose entries were written as `was`, with those `now` writes
/// otherwise changed and those it does not write gone. An entry both write
/// alike is left as it stands, whatever is wrong with it.
pub(crate) fn restated(
    editor: &DocumentEditor,
    mut dict: Dict,
    was: &[Entry],
    now: Vec<Entry>,
) -> Result<Dict, MeasureError> {
    for (key, _) in was {
        if !now.iter().any(|(other, _)| other == key) {
            remove(&mut dict, editor.intern(key.as_bytes()));
        }
    }
    for entry in now {
        if !was.contains(&entry) {
            let (key, stated) = entry;
            dict.insert(editor.intern(key.as_bytes()), stated?);
        }
    }
    Ok(dict)
}

/// A dictionary that says its `/Type`, and its `/Subtype` where it has one.
pub(crate) fn typed(editor: &DocumentEditor, kind: &[u8], subtype: Option<&[u8]>) -> Dict {
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(kind)));
    if let Some(subtype) = subtype {
        dict.insert(Name::SUBTYPE, Object::Name(editor.intern(subtype)));
    }
    dict
}

/// Takes `key` out of `dict`.
fn remove(dict: &mut Dict, key: Name) {
    if dict.contains_key(key) {
        let kept = dict.iter().filter(|(name, _)| *name != key);
        *dict = kept.cloned().collect();
    }
}

pub(crate) fn invalid(key: &'static str, fault: Fault) -> MeasureError {
    MeasureError::Invalid { key, fault }
}

/// `value` as a number a file can state.
fn real(key: &'static str, value: f64) -> Result<Object, MeasureError> {
    if value.is_finite() {
        Ok(Object::Real(value))
    } else {
        Err(invalid(key, Fault::NotFinite))
    }
}

pub(crate) fn reals(key: &'static str, values: &[f64]) -> Result<Object, MeasureError> {
    values
        .iter()
        .map(|value| real(key, *value))
        .collect::<Result<Vec<Object>, MeasureError>>()
        .map(Object::Array)
}

/// A text string (7.9.2.2), in the forms every version reads.
fn text(value: &str) -> Object {
    Object::String(encode_text_string(value, (1, 7)))
}

/// The name a table gives `which`.
pub(crate) fn spelled<T: PartialEq>(
    editor: &DocumentEditor,
    which: T,
    names: &[(T, &[u8])],
) -> Object {
    names
        .iter()
        .find(|(value, _)| *value == which)
        .map_or(Object::Null, |(_, name)| Object::Name(editor.intern(name)))
}

/// Which of the values a table names `dict`'s name at `key` is.
pub(crate) fn one_of<R: Resolve + ?Sized, T: Copy>(
    doc: &R,
    dict: &Dict,
    key: &[u8],
    names: &[(T, &[u8])],
) -> Option<T> {
    let name = name_of(doc, dict, key)?;
    names
        .iter()
        .find(|(_, spelled)| **spelled == *name)
        .map(|(value, _)| *value)
}

/// The bytes of `dict`'s name at `key`.
pub(crate) fn name_of<R: Resolve + ?Sized>(doc: &R, dict: &Dict, key: &[u8]) -> Option<Arc<[u8]>> {
    let mut held = None;
    let name = value(doc, dict, key, &mut held)?.as_name()?;
    doc.name_bytes(name)
}

/// `dict`'s number at `key`.
pub(crate) fn number<R: Resolve + ?Sized>(doc: &R, dict: &Dict, key: &[u8]) -> Option<f64> {
    let mut held = None;
    value(doc, dict, key, &mut held)?.as_number()
}

/// `dict`'s array of `N` numbers at `key`; `None` for one of another length or
/// holding anything else.
pub(crate) fn numbers<R: Resolve + ?Sized, const N: usize>(
    doc: &R,
    dict: &Dict,
    key: &[u8],
) -> Option<[f64; N]> {
    let mut held = None;
    let array = value(doc, dict, key, &mut held)?.as_array()?;
    if array.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (number, entry) in out.iter_mut().zip(array) {
        let mut held = None;
        *number = followed(doc, entry, &mut held).as_number()?;
    }
    Some(out)
}
