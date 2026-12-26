//! Maps (ISO 32000-2 12.10): where on the earth a viewport, an image, a form
//! XObject or a 3D scene lies.
//!
//! Design: `docs/design/geospatial.md`.
//! Feature documentation: `docs/features/editing.md`.
//!
//! A [`GeoMeasure`] is the measure of a map: the [`CoordinateSystem`] its
//! places are in and the [`Registration`] that says which places known
//! positions show. A [`PointData`] is a list of places of its own. Both are
//! read and written with the object that holds them, by [`crate::measure`],
//! and by the same rules. [`Georeference`] says which place each point of a
//! map shows.
//!
//! Sources: the approved errata to ISO 32000-2 (PDF Association), which quote
//! Table 269's `/GPTS`, `/LPTS` and `/PCSM` and 12.10.3, and the Arlington
//! PDF model, which gives the keys, types, names and versions of the rest.

mod georeference;

use std::mem::size_of;

use tinker_pdf_cos::{
    decode_text_string, limits, Dict, DocumentEditor, Name, Object, PdfString, Resolve,
};

use crate::copies::{followed, value, Copies};
use crate::measure::{
    invalid, name_of, numbers, one_of, reals, restated, spelled, typed, Entry, Fault, MeasureError,
};

pub use georeference::{GeoError, Georeference};

/// The version every entry here came with; the ones a 1.7 document may hold
/// came first with [`EXTENSION`].
pub(crate) const VERSION: (u8, u8) = (2, 0);

/// The developer extension that brought them to PDF 1.7: its prefix, base
/// version and level.
pub(crate) const EXTENSION: (&str, (u8, u8), i64) = ("ADBE", (1, 7), 3);

/// A map's measure (12.10.2 Table 269): the system its places are in, and
/// which of them known positions of the map show.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GeoMeasure {
    /// `/Bounds`: the corners of a polygon in the unit square
    /// ([`Registration`]), as the file states them: the part of the holder
    /// that is the map. Empty where it is not stated.
    pub bounds: Vec<[f64; 2]>,
    /// `/GCS`: the system the places are in. Required.
    pub system: Option<CoordinateSystem>,
    /// `/DCS`: the system places are to be shown to a person in, where that
    /// is another.
    pub display_system: Option<CoordinateSystem>,
    /// `/PDU`: the units measurements are to be shown in.
    pub display_units: Option<DisplayUnits>,
    /// `/GPTS` and `/LPTS`: which places known positions show.
    pub registration: Registration,
    /// `/PCSM` (PDF 2.0): the matrix that takes a position to the projected
    /// system's coordinates, three numbers for each of `x`, `y`, `z` and 1.
    /// It has priority over [`Self::registration`], and means nothing under a
    /// geographic system.
    pub matrix: Option<[f64; 12]>,
}

/// Which places known positions show: the `n`th place is the `n`th
/// position's.
///
/// Under a geographic system a place is a latitude and a longitude in
/// degrees, under a projected one an easting and a northing in the system's
/// units, or, in files written to the 1.7 extension, a latitude and a
/// longitude there too. A position is a point of the unit square, which is
/// mapped to the box of the viewport, the image or the form XObject.
///
/// Either list is empty where its entry is not stated, or is no list of such
/// points.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Registration {
    /// Of everything but a 3D scene: pairs.
    Flat {
        /// `/GPTS`. Required.
        places: Vec<[f64; 2]>,
        /// `/LPTS`. Required, and as many as there are places.
        positions: Vec<[f64; 2]>,
    },
    /// Of a 3D or a rich media annotation's scene: triples, a place's third
    /// number its elevation, and a position a point of the scene's own space.
    Scene {
        /// `/GPTS`. Required.
        places: Vec<[f64; 3]>,
        /// `/LPTS`. Required, and as many as there are places.
        positions: Vec<[f64; 3]>,
    },
}

impl GeoMeasure {
    /// The map in which each of `positions`, a point of the unit square, shows
    /// the place at its index in `places`, given in `system`.
    #[must_use]
    pub fn new(
        system: CoordinateSystem,
        places: Vec<[f64; 2]>,
        positions: Vec<[f64; 2]>,
    ) -> GeoMeasure {
        GeoMeasure::over(system, Registration::Flat { places, positions })
    }

    /// The same of a 3D scene, whose `places` have an elevation and whose
    /// `positions` are points of its own space.
    #[must_use]
    pub fn of_scene(
        system: CoordinateSystem,
        places: Vec<[f64; 3]>,
        positions: Vec<[f64; 3]>,
    ) -> GeoMeasure {
        GeoMeasure::over(system, Registration::Scene { places, positions })
    }

    /// The map whose known positions show the places `registration` says, in
    /// a system that is still to be stated ([`Self::system`]).
    #[must_use]
    pub fn of(registration: Registration) -> GeoMeasure {
        GeoMeasure {
            bounds: Vec::new(),
            system: None,
            display_system: None,
            display_units: None,
            registration,
            matrix: None,
        }
    }

    fn over(system: CoordinateSystem, registration: Registration) -> GeoMeasure {
        GeoMeasure {
            system: Some(system),
            ..GeoMeasure::of(registration)
        }
    }

    /// The measure `dict` states, of a 3D scene where `scene` says so.
    pub(crate) fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        scene: bool,
        copies: &mut Copies,
    ) -> GeoMeasure {
        GeoMeasure {
            bounds: points(doc, dict, b"Bounds", copies),
            system: CoordinateSystem::read(doc, dict, b"GCS", copies),
            display_system: CoordinateSystem::read(doc, dict, b"DCS", copies),
            display_units: DisplayUnits::read(doc, dict),
            registration: if scene {
                Registration::Scene {
                    places: points(doc, dict, b"GPTS", copies),
                    positions: points(doc, dict, b"LPTS", copies),
                }
            } else {
                Registration::Flat {
                    places: points(doc, dict, b"GPTS", copies),
                    positions: points(doc, dict, b"LPTS", copies),
                }
            },
            matrix: numbers(doc, dict, b"PCSM"),
        }
    }

    /// What this writes, of a 3D scene where `scene` says so.
    pub(crate) fn entries(&self, editor: &DocumentEditor, scene: bool) -> Vec<Entry> {
        let mut out: Vec<Entry> = Vec::new();
        if !self.bounds.is_empty() {
            out.push(("Bounds", within("Bounds", &self.bounds)));
        }
        let system = match &self.system {
            Some(system) => system.dictionary(editor, "GCS").map(Object::Dict),
            None => Err(invalid("GCS", Fault::Missing)),
        };
        out.push(("GCS", system));
        if let Some(system) = &self.display_system {
            out.push(("DCS", system.dictionary(editor, "DCS").map(Object::Dict)));
        }
        if let Some(units) = &self.display_units {
            out.push(("PDU", Ok(units.array(editor))));
        }
        let (places, positions) = match &self.registration {
            Registration::Flat { places, positions } if !scene => (
                flat("GPTS", places),
                paired(places.len(), positions.len()).and_then(|()| within("LPTS", positions)),
            ),
            Registration::Scene { places, positions } if scene => (
                flat("GPTS", places),
                paired(places.len(), positions.len()).and_then(|()| flat("LPTS", positions)),
            ),
            // Pairs in a scene, or triples in a plane.
            _ => (
                Err(invalid("GPTS", Fault::Mismatched)),
                Err(invalid("LPTS", Fault::Mismatched)),
            ),
        };
        out.push(("GPTS", places));
        out.push(("LPTS", positions));
        if let Some(matrix) = &self.matrix {
            let stated = if editor.declared_version() < VERSION {
                Err(invalid("PCSM", Fault::Later))
            } else {
                reals("PCSM", matrix)
            };
            out.push(("PCSM", stated));
        }
        out
    }

    /// The dictionary that says this: `standing`, which reads as `was`, with
    /// what differs written into it, or a new one.
    pub(crate) fn dictionary(
        &self,
        editor: &DocumentEditor,
        scene: bool,
        standing: Option<(&GeoMeasure, &Dict)>,
    ) -> Result<Dict, MeasureError> {
        let now = self.entries(editor, scene);
        match standing {
            Some((was, dict)) => restated(editor, dict.clone(), &was.entries(editor, scene), now),
            None => restated(editor, typed(editor, b"Measure", Some(b"GEO")), &[], now),
        }
    }
}

/// A coordinate system, by the text that defines it, by a code, or by both
/// (12.10.3 and 12.10.4, Tables 270 and 271).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CoordinateSystem {
    /// `/Type`. Required; where a file leaves it out, what the text's first
    /// word says.
    pub kind: SystemKind,
    /// `/WKT`: the definition, as well-known text.
    pub text: Option<String>,
    /// `/EPSG`: the system's code in the EPSG registry. This engine carries no
    /// copy of the registry, so a system stated by its code alone is handed
    /// back and not understood.
    pub epsg: Option<u32>,
}

/// Which of the two dictionaries states a coordinate system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SystemKind {
    /// `/GEOGCS`: a place is an angle north of the equator and one east of a
    /// meridian.
    Geographic,
    /// `/PROJCS`: a place is a distance along each axis of a flat map.
    Projected,
}

const SYSTEM_KINDS: [(SystemKind, &[u8]); 2] = [
    (SystemKind::Geographic, b"GEOGCS"),
    (SystemKind::Projected, b"PROJCS"),
];

impl CoordinateSystem {
    /// A system of which nothing but its kind is stated yet: its text, its
    /// code or both are to be.
    #[must_use]
    pub fn new(kind: SystemKind) -> CoordinateSystem {
        CoordinateSystem {
            kind,
            text: None,
            epsg: None,
        }
    }

    /// The system `text` defines, which is well-known text.
    #[must_use]
    pub fn from_text(kind: SystemKind, text: &str) -> CoordinateSystem {
        CoordinateSystem {
            text: Some(text.to_owned()),
            ..CoordinateSystem::new(kind)
        }
    }

    /// The system the EPSG registry files under `code`.
    #[must_use]
    pub fn from_code(kind: SystemKind, code: u32) -> CoordinateSystem {
        CoordinateSystem {
            epsg: Some(code),
            ..CoordinateSystem::new(kind)
        }
    }

    /// The system `dict` states at `key`: `None` where neither its type nor
    /// its text says which kind it is.
    fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        key: &[u8],
        copies: &mut Copies,
    ) -> Option<CoordinateSystem> {
        let mut held = None;
        let system = value(doc, dict, key, &mut held)?.as_dict()?;
        let text = copies.bytes(doc, system, b"WKT").map(ascii);
        let mut held = None;
        let epsg = value(doc, system, b"EPSG", &mut held)
            .and_then(Object::as_int)
            .and_then(|code| u32::try_from(code).ok());
        let kind = one_of(doc, system, b"Type", &SYSTEM_KINDS)
            .or_else(|| text.as_deref().and_then(kind_of))?;
        Some(CoordinateSystem { kind, text, epsg })
    }

    /// The dictionary, new each time: a file's own is left as it stands where
    /// it says the same, and what stands beside another system's definition is
    /// about that system.
    fn dictionary(&self, editor: &DocumentEditor, key: &'static str) -> Result<Dict, MeasureError> {
        let mut out = Dict::new();
        out.insert(Name::TYPE, spelled(editor, self.kind, &SYSTEM_KINDS));
        if let Some(code) = self.epsg {
            out.insert(editor.intern(b"EPSG"), Object::Int(i64::from(code)));
        }
        match &self.text {
            Some(text) if text.is_ascii() => {
                out.insert(
                    editor.intern(b"WKT"),
                    Object::String(PdfString::literal(text.clone().into_bytes())),
                );
            }
            Some(_) => return Err(invalid("WKT", Fault::NotAscii)),
            None if self.epsg.is_none() => return Err(invalid(key, Fault::Missing)),
            None => {}
        }
        Ok(out)
    }
}

/// An ASCII string (7.9.2.4) read as one, and one that is not by whichever
/// encoding its bytes are.
fn ascii(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|other| decode_text_string(other.as_bytes()))
}

/// What a definition's first word says it is a definition of.
fn kind_of(text: &str) -> Option<SystemKind> {
    let word: String = text
        .trim_start()
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .take(16)
        .map(|letter| letter.to_ascii_uppercase())
        .collect();
    match word.as_str() {
        "GEOGCS" | "GEOGCRS" | "GEOGRAPHICCRS" | "GEODCRS" | "GEODETICCRS" => {
            Some(SystemKind::Geographic)
        }
        "PROJCS" | "PROJCRS" | "PROJECTEDCRS" => Some(SystemKind::Projected),
        _ => None,
    }
}

/// The units a map's measurements are to be shown in (Table 269's `/PDU`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DisplayUnits {
    /// Of a distance.
    pub linear: LinearUnit,
    /// Of an area.
    pub area: AreaUnit,
    /// Of an angle.
    pub angular: AngularUnit,
}

/// A unit distances are shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinearUnit {
    /// `/M`.
    Metre,
    /// `/KM`.
    Kilometre,
    /// `/FT`: the international foot.
    Foot,
    /// `/USFT`: the United States survey foot.
    SurveyFoot,
    /// `/MI`: the international mile.
    Mile,
    /// `/NM`: the international nautical mile.
    NauticalMile,
}

/// A unit areas are shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AreaUnit {
    /// `/SQM`.
    SquareMetre,
    /// `/HA`.
    Hectare,
    /// `/SQKM`.
    SquareKilometre,
    /// `/SQFT`.
    SquareFoot,
    /// `/A`.
    Acre,
    /// `/SQMI`.
    SquareMile,
}

/// A unit angles are shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AngularUnit {
    /// `/DEG`.
    Degree,
    /// `/GRD`: a four-hundredth of a turn.
    Grad,
}

const LINEAR_UNITS: [(LinearUnit, &[u8]); 6] = [
    (LinearUnit::Metre, b"M"),
    (LinearUnit::Kilometre, b"KM"),
    (LinearUnit::Foot, b"FT"),
    (LinearUnit::SurveyFoot, b"USFT"),
    (LinearUnit::Mile, b"MI"),
    (LinearUnit::NauticalMile, b"NM"),
];

const AREA_UNITS: [(AreaUnit, &[u8]); 6] = [
    (AreaUnit::SquareMetre, b"SQM"),
    (AreaUnit::Hectare, b"HA"),
    (AreaUnit::SquareKilometre, b"SQKM"),
    (AreaUnit::SquareFoot, b"SQFT"),
    (AreaUnit::Acre, b"A"),
    (AreaUnit::SquareMile, b"SQMI"),
];

const ANGULAR_UNITS: [(AngularUnit, &[u8]); 2] =
    [(AngularUnit::Degree, b"DEG"), (AngularUnit::Grad, b"GRD")];

impl DisplayUnits {
    /// Distances in `linear`, areas in `area` and angles in `angular`.
    #[must_use]
    pub fn new(linear: LinearUnit, area: AreaUnit, angular: AngularUnit) -> DisplayUnits {
        DisplayUnits {
            linear,
            area,
            angular,
        }
    }

    fn read<R: Resolve + ?Sized>(doc: &R, dict: &Dict) -> Option<DisplayUnits> {
        let mut held = None;
        let listed = value(doc, dict, b"PDU", &mut held)?.as_array()?;
        let [linear, area, angular] = listed else {
            return None;
        };
        Some(DisplayUnits {
            linear: named(doc, linear, &LINEAR_UNITS)?,
            area: named(doc, area, &AREA_UNITS)?,
            angular: named(doc, angular, &ANGULAR_UNITS)?,
        })
    }

    fn array(&self, editor: &DocumentEditor) -> Object {
        Object::Array(vec![
            spelled(editor, self.linear, &LINEAR_UNITS),
            spelled(editor, self.area, &AREA_UNITS),
            spelled(editor, self.angular, &ANGULAR_UNITS),
        ])
    }
}

/// A list of places beside a map (12.10.5 Table 272's `/PtData`): the same
/// numbers said of each.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PointData {
    /// `/Names`: what each number of a point is. Required.
    pub axes: Vec<PointAxis>,
    /// `/XPTS`: the points, each with a number for each of [`Self::axes`].
    /// Required; empty where one of them is not that.
    pub points: Vec<Vec<f64>>,
}

/// What one number of a [`PointData`]'s point is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PointAxis {
    /// `/LAT`: a latitude in degrees.
    Latitude,
    /// `/LON`: a longitude in degrees.
    Longitude,
    /// `/ALT`: an altitude.
    Altitude,
    /// A name the table does not define. Read, and written nowhere it does
    /// not stand.
    Other(String),
}

impl PointAxis {
    /// The name the table gives this, or why it gives none.
    fn name(&self) -> Result<&'static [u8], MeasureError> {
        match self {
            PointAxis::Latitude => Ok(b"LAT"),
            PointAxis::Longitude => Ok(b"LON"),
            PointAxis::Altitude => Ok(b"ALT"),
            PointAxis::Other(_) => Err(invalid("Names", Fault::NotAllowed)),
        }
    }
}

impl PointData {
    /// `points`, the numbers of each being what `axes` say.
    #[must_use]
    pub fn new(axes: Vec<PointAxis>, points: Vec<Vec<f64>>) -> PointData {
        PointData { axes, points }
    }

    /// The points `dict` states, or `None` where its subtype is not the one
    /// the table defines.
    pub(crate) fn read<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        copies: &mut Copies,
    ) -> Option<PointData> {
        if name_of(doc, dict, b"Subtype").is_some_and(|name| *name != *b"Cloud") {
            return None;
        }
        let axes = PointData::axes(doc, dict, copies).unwrap_or_default();
        let points = PointData::points(doc, dict, axes.len(), copies).unwrap_or_default();
        Some(PointData { axes, points })
    }

    fn axes<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        copies: &mut Copies,
    ) -> Option<Vec<PointAxis>> {
        let mut held = None;
        let listed = value(doc, dict, b"Names", &mut held)?.as_array()?;
        listed
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .map(|entry| {
                let mut held = None;
                let name = doc.name_bytes(followed(doc, entry, &mut held).as_name()?)?;
                if !copies.charge(size_of::<PointAxis>()) || !copies.charge(name.len()) {
                    return None;
                }
                Some(match &*name {
                    b"LAT" => PointAxis::Latitude,
                    b"LON" => PointAxis::Longitude,
                    b"ALT" => PointAxis::Altitude,
                    other => PointAxis::Other(String::from_utf8_lossy(other).into_owned()),
                })
            })
            .collect()
    }

    fn points<R: Resolve + ?Sized>(
        doc: &R,
        dict: &Dict,
        axes: usize,
        copies: &mut Copies,
    ) -> Option<Vec<Vec<f64>>> {
        let mut held = None;
        let listed = value(doc, dict, b"XPTS", &mut held)?.as_array()?;
        listed
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .map(|entry| {
                let mut held = None;
                let point = followed(doc, entry, &mut held).as_array()?;
                let cost = size_of::<Vec<f64>>().saturating_add(size_of::<f64>() * point.len());
                if point.len() != axes || !copies.charge(cost) {
                    return None;
                }
                point
                    .iter()
                    .map(|number| {
                        let mut held = None;
                        followed(doc, number, &mut held).as_number()
                    })
                    .collect()
            })
            .collect()
    }

    fn entries(&self, editor: &DocumentEditor) -> Vec<Entry> {
        let names = if self.axes.is_empty() {
            Err(invalid("Names", Fault::Missing))
        } else {
            self.axes
                .iter()
                .map(|axis| Ok(Object::Name(editor.intern(axis.name()?))))
                .collect::<Result<Vec<Object>, MeasureError>>()
                .map(Object::Array)
        };
        let points = self
            .points
            .iter()
            .map(|point| {
                if point.len() == self.axes.len() {
                    reals("XPTS", point)
                } else {
                    Err(invalid("XPTS", Fault::Mismatched))
                }
            })
            .collect::<Result<Vec<Object>, MeasureError>>();
        vec![("Names", names), ("XPTS", points.map(Object::Array))]
    }

    /// The dictionary that says this, as [`GeoMeasure::dictionary`]'s does.
    pub(crate) fn dictionary(
        &self,
        editor: &DocumentEditor,
        standing: Option<(&PointData, &Dict)>,
    ) -> Result<Dict, MeasureError> {
        let now = self.entries(editor);
        match standing {
            Some((was, dict)) => restated(editor, dict.clone(), &was.entries(editor), now),
            None => restated(editor, typed(editor, b"PtData", Some(b"Cloud")), &[], now),
        }
    }
}

/// `dict`'s array at `key`, taken `N` numbers at a time: empty for one that
/// holds anything else, or not a whole number of points, or that the budget
/// does not pay for.
fn points<R: Resolve + ?Sized, const N: usize>(
    doc: &R,
    dict: &Dict,
    key: &[u8],
    copies: &mut Copies,
) -> Vec<[f64; N]> {
    let mut held = None;
    let Some(listed) = value(doc, dict, key, &mut held).and_then(Object::as_array) else {
        return Vec::new();
    };
    if listed.len() % N != 0 || !copies.charge(size_of::<f64>().saturating_mul(listed.len())) {
        return Vec::new();
    }
    listed
        .chunks_exact(N)
        .map(|numbers| {
            let mut point = [0.0; N];
            for (number, entry) in point.iter_mut().zip(numbers) {
                let mut held = None;
                *number = followed(doc, entry, &mut held).as_number()?;
            }
            Some(point)
        })
        .collect::<Option<Vec<[f64; N]>>>()
        .unwrap_or_default()
}

/// `points` as one array of their numbers. One without points is not stated.
fn flat<const N: usize>(key: &'static str, points: &[[f64; N]]) -> Result<Object, MeasureError> {
    if points.is_empty() {
        return Err(invalid(key, Fault::Missing));
    }
    reals(key, points.as_flattened())
}

/// The same of points of the unit square.
fn within(key: &'static str, points: &[[f64; 2]]) -> Result<Object, MeasureError> {
    let outside = |number: &f64| number.is_finite() && !(0.0..=1.0).contains(number);
    if points.as_flattened().iter().any(outside) {
        return Err(invalid(key, Fault::OutOfRange));
    }
    flat(key, points)
}

/// Refuses positions that are not one a place.
fn paired(places: usize, positions: usize) -> Result<(), MeasureError> {
    if positions != 0 && positions != places {
        return Err(invalid("LPTS", Fault::Mismatched));
    }
    Ok(())
}

/// Which of the values a table names the name `object` is.
fn named<R: Resolve + ?Sized, T: Copy>(
    doc: &R,
    object: &Object,
    names: &[(T, &[u8])],
) -> Option<T> {
    let mut held = None;
    let name = doc.name_bytes(followed(doc, object, &mut held).as_name()?)?;
    names
        .iter()
        .find(|(_, spelled)| **spelled == *name)
        .map(|(value, _)| *value)
}
