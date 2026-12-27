//! What a map shows where: the affine between the positions a
//! [`Registration`] knows and their places, and the coordinate system the
//! places are in.

use tinker_pdf_math::geo::{Position, System};
use tinker_pdf_math::{to_degrees, to_radians};

use super::{GeoMeasure, Registration, SystemKind};
use crate::measure::Viewport;

/// How much less than the other the lesser of a matrix's two stretches may be:
/// under this, it is what rounding left of none at all.
const FLAT: f64 = 1e-12;

/// A turn, in degrees.
const TURN: f64 = 360.0;

/// The latitude of a pole, in degrees.
const POLE: f64 = 90.0;

/// How far past a pole a latitude is still the pole's, in degrees: what the
/// sums of a map drawn to the pole may leave, and under a millimetre.
const PAST: f64 = 1e-9;

/// The most passes a height is looked for in, each of which leaves some
/// hundred-thousandth of what the one before did.
const PASSES: usize = 4;

/// A map laid on the box that holds it: which place each point shows, and
/// where each place is shown.
///
/// The points are the box's own space's: a page's, for a viewport's. A place
/// is a latitude and a longitude in degrees, north and east being more.
///
/// What a click on a map is on, and where on the page a place is:
///
/// ```
/// # use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, Georeference, SystemKind};
/// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
/// # let degrees = "GEOGCS[\"WGS 84\",\
/// #     DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563]],\
/// #     PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]]";
/// # let metres = format!(
/// #     "PROJCS[\"WGS 84 / UTM zone 31N\",{degrees},PROJECTION[\"Transverse_Mercator\"],\
/// #      PARAMETER[\"latitude_of_origin\",0],PARAMETER[\"central_meridian\",3],\
/// #      PARAMETER[\"scale_factor\",0.9996],PARAMETER[\"false_easting\",500000],\
/// #      PARAMETER[\"false_northing\",0],UNIT[\"metre\",1]]"
/// # );
/// # let places = vec![[500000.0, 5700000.0], [500000.0, 5710000.0], [510000.0, 5710000.0]];
/// # let corners = corners[..3].to_vec();
/// # let system = CoordinateSystem::from_text(SystemKind::Projected, &metres);
/// # let map = GeoMeasure::new(system, places, corners);
/// // Ten kilometres of a grid of metres, on a box of 200 points.
/// let map: Georeference = map.georeference([0.0, 0.0, 200.0, 200.0])?;
/// assert_eq!(map.projected_at(100.0, 50.0)?.map(f64::round), [505000.0, 5702500.0]);
/// let [north, east] = map.place_at(0.0, 0.0)?;
/// assert_eq!(east.round(), 3.0, "its left side is the meridian that the grid goes by");
/// // And back.
/// let [x, y] = map.position_of([north, east])?;
/// assert!(x.abs() < 1e-3 && y.abs() < 1e-3);
/// let [x, y] = map.position_of_projected([510000.0, 5710000.0])?;
/// assert_eq!((x.round(), y.round()), (200.0, 200.0));
/// # Ok::<(), tinker_pdf::geo::GeoError>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Georeference {
    /// From a point to the numbers `/GPTS` states a place in.
    registered: Affine,
    /// Whether those are a latitude and a longitude.
    degrees: bool,
    /// From a point to an easting and a northing, or why it has none.
    projected: Result<Affine, GeoError>,
    /// The system the map's own text defines, or why it defines none.
    system: Result<System, GeoError>,
}

/// Why there is no [`Georeference`], or no answer from one.
///
/// ```
/// # use tinker_pdf::geo::{CoordinateSystem, GeoError, GeoMeasure, SystemKind};
/// # use tinker_pdf::measure::Viewport;
/// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
/// # let places = vec![[52.0, 4.0], [52.5, 4.0], [52.5, 5.0], [52.0, 5.0]];
/// let plain = Viewport::new([0.0, 0.0, 288.0, 288.0]);
/// assert_eq!(plain.georeference().err(), Some(GeoError::NoMap));
/// // A map whose system is said by its code alone, for which there is no registry here.
/// let system = CoordinateSystem::from_code(SystemKind::Geographic, 4326);
/// let map = GeoMeasure::new(system, places, corners).georeference([0.0, 0.0, 1.0, 1.0])?;
/// assert!(map.place_at(0.5, 0.5).is_ok(), "what it states itself is known");
/// assert_eq!(map.wgs84_at(0.5, 0.5), Err(GeoError::Code(4326)));
/// # Ok::<(), GeoError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GeoError {
    /// The viewport has no map: no measure, or one of another kind.
    ///
    /// Remedy: ask of a viewport that has a map (`Page::viewports`).
    NoMap,
    /// The map is a scene's, whose positions are points of its own space.
    ///
    /// Remedy: ask of the 3D artwork itself (`Page::artworks`).
    Scene,
    /// The box has no area, or a corner that is not finite.
    ///
    /// Remedy: give the viewport a box that has an area.
    NoArea,
    /// The places the map states do not say where it lies: fewer than three
    /// positions have one, or those that have are all on one line, or the
    /// map's own projection does not hold them.
    ///
    /// Remedy: have the program that made the map state three places that are
    /// not on one line.
    Unregistered,
    /// The map does not say which coordinate system it is in.
    ///
    /// Remedy: have the program that made the map state its coordinate system.
    NoSystem,
    /// The map states its coordinate system by this code of the EPSG registry
    /// alone, and no copy of the registry is carried.
    ///
    /// Remedy: have the program that made the map write the system out as text
    /// (`/WKT`).
    Code(u32),
    /// The text that defines the map's coordinate system is not understood:
    /// what stopped it, in words.
    ///
    /// Remedy: have the program that made the map write its system as OGC's
    /// well-known text, by a projection that is read.
    Definition(String),
    /// The map is in a geographic system, which has no eastings and northings.
    ///
    /// Remedy: ask for the latitude and the longitude.
    Geographic,
    /// The point shows no place, or the place is shown at no point: it is past
    /// a pole, or where the map's projection holds nothing.
    ///
    /// Remedy: ask for a place that the map shows.
    OffTheMap,
    /// The definition does not say how its datum lies about WGS 84.
    ///
    /// Remedy: ask in the map's own datum, or have the map state how that lies
    /// about WGS 84.
    NoTransformation,
}

impl core::fmt::Display for GeoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            GeoError::NoMap => "there is no map here",
            GeoError::Scene => "the map is a 3D scene's",
            GeoError::NoArea => "the map's box has no area",
            GeoError::Unregistered => "the places the map states do not say where it lies",
            GeoError::NoSystem => "the map states no coordinate system",
            GeoError::Code(code) => {
                return write!(
                    f,
                    "the map states its coordinate system by its code alone, EPSG:{code}"
                )
            }
            GeoError::Definition(what) => {
                return write!(f, "the map's coordinate system is not understood: {what}")
            }
            GeoError::Geographic => "the map is in latitudes and longitudes, and has no eastings",
            GeoError::OffTheMap => "the map shows no such place",
            GeoError::NoTransformation => {
                "the map's coordinate system does not say how it lies about WGS 84"
            }
        })
    }
}

impl std::error::Error for GeoError {}

impl Viewport {
    /// The map this viewport is a window onto, laid on the page.
    ///
    /// ```
    /// # use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, SystemKind};
    /// # use tinker_pdf::measure::Viewport;
    /// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    /// # let degrees = "GEOGCS[\"WGS 84\",\
    /// #     DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563]],\
    /// #     PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]]";
    /// # let places = vec![[52.0, 4.0], [52.5, 4.0], [52.5, 5.0], [52.0, 5.0]];
    /// # let system = CoordinateSystem::from_text(SystemKind::Geographic, degrees);
    /// # let map = GeoMeasure::new(system, places, corners);
    /// // The middle of a page that a map fills.
    /// let viewport = Viewport::new([0.0, 0.0, 288.0, 288.0]).with_measure(map);
    /// let map = viewport.georeference()?;
    /// let [north, east] = map.place_at(144.0, 144.0)?;
    /// assert!((north - 52.25).abs() < 1e-9 && (east - 4.5).abs() < 1e-9);
    /// # Ok::<(), tinker_pdf::geo::GeoError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// When it has none, or the one it has does not say where it lies.
    pub fn georeference(&self) -> Result<Georeference, GeoError> {
        self.measure
            .as_ref()
            .and_then(crate::measure::Measure::geospatial)
            .ok_or(GeoError::NoMap)?
            .georeference(self.bbox)
    }
}

impl GeoMeasure {
    /// This map laid on `bbox`, two opposite corners of the box that holds
    /// it: a viewport's or a form XObject's `/BBox`, and `[0, 0, 1, 1]` for an
    /// image, which is drawn in the unit square. The first corner is the unit
    /// square's `(0, 0)`, and the second its `(1, 1)`.
    ///
    /// The registration's positions and places give the affine that fits them
    /// best: the one that has each place where it is stated, for three
    /// positions, or for more that agree on one; otherwise the one the
    /// squares of whose misses add up to least. Under a projected system it is
    /// among eastings and northings, which [`Self::matrix`] gives first where
    /// the map has one, and which places stated in degrees are projected to.
    ///
    /// A system that is not understood keeps the map from answering what needs
    /// it, and not from being laid.
    ///
    /// ```
    /// # use tinker_pdf::geo::{CoordinateSystem, GeoError, GeoMeasure, SystemKind};
    /// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    /// # let degrees = "GEOGCS[\"WGS 84\",\
    /// #     DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563]],\
    /// #     PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]]";
    /// # let places = vec![[52.0, 4.0], [52.5, 4.0], [52.5, 5.0], [52.0, 5.0]];
    /// # let system = CoordinateSystem::from_text(SystemKind::Geographic, degrees);
    /// # let map = GeoMeasure::new(system, places, corners);
    /// // A picture that is a map, by the part of it that is seen: from nought to one either way.
    /// let picture = map.georeference([0.0, 0.0, 1.0, 1.0])?;
    /// assert_eq!(picture.registered_at(1.0, 0.0), [52.0, 5.0]);
    /// assert_eq!(map.georeference([0.0, 0.0, 0.0, 1.0]).err(), Some(GeoError::NoArea));
    /// # Ok::<(), GeoError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// When `bbox` has no area, or the registration does not say where the
    /// map lies.
    pub fn georeference(&self, bbox: [f64; 4]) -> Result<Georeference, GeoError> {
        let Registration::Flat { places, positions } = &self.registration else {
            return Err(GeoError::Scene);
        };
        let [x0, y0, x1, y1] = bbox;
        let (width, height) = (x1 - x0, y1 - y0);
        let area = width * height;
        if area == 0.0 || !area.is_finite() {
            return Err(GeoError::NoArea);
        }
        // The shorter of the two lists says which positions have places.
        let points: Vec<[f64; 2]> = positions
            .iter()
            .take(places.len())
            .map(|[u, v]| [x0 + width * u, y0 + height * v])
            .collect();
        let places = places.get(..points.len()).unwrap_or_default();

        let geographic = self
            .system
            .as_ref()
            .is_some_and(|system| system.kind == SystemKind::Geographic);
        // 12.10.2 Table 269: the matrix means nothing under a geographic
        // system.
        let stated = self.matrix.as_ref().filter(|_| !geographic);
        let stated = stated.and_then(|matrix| Affine::of_matrix(matrix, [x0, y0], [width, height]));
        let fitted = Affine::fit(&points, places);
        // A projected system's places are eastings and northings, and degrees
        // in what was written to the dictionaries' first form.
        let degrees = fitted.is_some()
            && (geographic
                || places.iter().all(|[latitude, longitude]| {
                    latitude.abs() <= POLE && longitude.abs() <= TURN
                }));
        let mut registered = fitted.or(stated).ok_or(GeoError::Unregistered)?;
        // Longitudes jump from 180 to -180, so a map that runs over the
        // antimeridian reads as one of the rest of the world, its east on its
        // left. None is printed so: its longitudes run on.
        if degrees && registered.is_mirrored() {
            let onward: Vec<[f64; 2]> = places
                .iter()
                .map(|[latitude, longitude]| {
                    let turn = if *longitude < 0.0 { TURN } else { 0.0 };
                    [*latitude, longitude + turn]
                })
                .collect();
            if let Some(onward) = Affine::fit(&points, &onward) {
                if !onward.is_mirrored() {
                    registered = onward;
                }
            }
        }

        let system = self.understood();
        let projected = if geographic {
            Err(GeoError::Geographic)
        } else if let Some(stated) = stated {
            Ok(stated)
        } else if !degrees {
            Ok(registered)
        } else {
            system.clone().and_then(|system| {
                let there: Option<Vec<[f64; 2]>> = places
                    .iter()
                    .map(|place| system.coordinates(place.map(to_radians)))
                    .collect();
                there
                    .and_then(|there| Affine::fit(&points, &there))
                    .ok_or(GeoError::Unregistered)
            })
        };
        Ok(Georeference {
            registered,
            degrees,
            projected,
            system,
        })
    }

    /// The system the map's text defines.
    fn understood(&self) -> Result<System, GeoError> {
        let system = self.system.as_ref().ok_or(GeoError::NoSystem)?;
        let Some(text) = &system.text else {
            return Err(system.epsg.map_or(GeoError::NoSystem, GeoError::Code));
        };
        let defined = System::parse(text).map_err(|why| GeoError::Definition(why.to_string()))?;
        let kind = match defined.projection() {
            Some(_) => SystemKind::Projected,
            None => SystemKind::Geographic,
        };
        if kind != system.kind {
            let other = "the definition is not of the kind its dictionary says";
            return Err(GeoError::Definition(other.to_owned()));
        }
        Ok(defined)
    }
}

impl Georeference {
    /// The place shown at `(x, y)`, in the numbers `/GPTS` states places in.
    ///
    /// Under a geographic system that is a latitude and a longitude in
    /// degrees, and the longitude goes on past 180 where the map does. Under a
    /// projected one it is an easting and a northing, or degrees where the
    /// file states those: these run evenly between the places it states, which
    /// a map's own do not, and [`Self::place_at`] has those.
    #[must_use]
    pub fn registered_at(&self, x: f64, y: f64) -> [f64; 2] {
        self.registered.forward([x, y])
    }

    /// Where `place`, given in those numbers, is shown, on the box or off it:
    /// `None` for a map whose places are all on one line.
    ///
    /// Of the longitudes a turn apart, which are one, it takes the one
    /// nearest the middle of the places the map states.
    ///
    /// ```
    /// # use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, SystemKind};
    /// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    /// # let degrees = "GEOGCS[\"WGS 84\",\
    /// #     DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563]],\
    /// #     PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]]";
    /// # let places = vec![[52.0, 4.0], [52.5, 4.0], [52.5, 5.0], [52.0, 5.0]];
    /// # let system = CoordinateSystem::from_text(SystemKind::Geographic, degrees);
    /// # let map = GeoMeasure::new(system, places, corners);
    /// let map = map.georeference([0.0, 0.0, 200.0, 100.0])?;
    /// // In the numbers that the map states places in, whether its system is known or not.
    /// let place = map.registered_at(50.0, 25.0);
    /// assert_eq!(place, [52.125, 4.25]);
    /// assert_eq!(map.position_of_registered(place), Some([50.0, 25.0]));
    /// # Ok::<(), tinker_pdf::geo::GeoError>(())
    /// ```
    #[must_use]
    pub fn position_of_registered(&self, place: [f64; 2]) -> Option<[f64; 2]> {
        let [first, mut second] = place;
        let away = second - self.registered.to[1];
        if self.degrees && away.abs() > TURN / 2.0 {
            second -= TURN * (away / TURN).round();
        }
        self.registered.inverse([first, second])
    }

    /// The easting and the northing at `(x, y)`, in the unit of length of the
    /// map's system: the coordinate that runs along a parallel first.
    ///
    /// # Errors
    ///
    /// When the map is in a geographic system, and when its places are in
    /// degrees and its system is not understood.
    pub fn projected_at(&self, x: f64, y: f64) -> Result<[f64; 2], GeoError> {
        Ok(self.projected()?.forward([x, y]))
    }

    /// Where the place at an easting and a northing is shown, on the box or
    /// off it.
    ///
    /// # Errors
    ///
    /// Those of [`Self::projected_at`], and [`GeoError::OffTheMap`] for a map
    /// whose places are all on one line.
    pub fn position_of_projected(&self, coordinates: [f64; 2]) -> Result<[f64; 2], GeoError> {
        let point = self.projected()?.inverse(coordinates);
        point.ok_or(GeoError::OffTheMap)
    }

    /// The latitude and the longitude shown at `(x, y)`, on the datum of the
    /// map's system and from its prime meridian, the longitude within half a
    /// turn of it.
    ///
    /// Under a geographic system they are what the map states, whether or not
    /// the system's definition is understood; under a projected one they are
    /// worked out through its projection.
    ///
    /// # Errors
    ///
    /// When the projected system is not understood, and
    /// [`GeoError::OffTheMap`] where the point shows no place.
    pub fn place_at(&self, x: f64, y: f64) -> Result<[f64; 2], GeoError> {
        let place = if self.is_geographic() {
            let [latitude, longitude] = self.registered_at(x, y);
            let on = latitude.abs() <= POLE + PAST && longitude.is_finite();
            on.then_some([latitude, longitude])
        } else {
            let coordinates = self.projected_at(x, y)?;
            let place = self.system()?.place(coordinates);
            place.map(|place| place.map(to_degrees))
        };
        place.map(on_the_globe).ok_or(GeoError::OffTheMap)
    }

    /// Where the place at a latitude and a longitude is shown, on the box or
    /// off it: what [`Self::place_at`] undoes.
    ///
    /// # Errors
    ///
    /// Those of [`Self::place_at`].
    pub fn position_of(&self, place: [f64; 2]) -> Result<[f64; 2], GeoError> {
        if !is_place(place) {
            return Err(GeoError::OffTheMap);
        }
        if self.is_geographic() {
            let point = self.position_of_registered(place);
            return point.ok_or(GeoError::OffTheMap);
        }
        let coordinates = self.system()?.coordinates(place.map(to_radians));
        self.position_of_projected(coordinates.ok_or(GeoError::OffTheMap)?)
    }

    /// The latitude and the longitude shown at `(x, y)` on WGS 84, from
    /// Greenwich: [`Self::place_at`]'s, taken there from the surface of its
    /// own datum's ellipsoid as the system's definition says.
    ///
    /// Where on a map a place is that a satellite receiver has measured, and the other way about:
    ///
    /// ```
    /// # use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, SystemKind};
    /// # let corners = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    /// # let degrees = "GEOGCS[\"WGS 84\",\
    /// #     DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563]],\
    /// #     PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]]";
    /// # let places = vec![[52.0, 4.0], [52.5, 4.0], [52.5, 5.0], [52.0, 5.0]];
    /// # let system = CoordinateSystem::from_text(SystemKind::Geographic, degrees);
    /// # let map = GeoMeasure::new(system, places, corners);
    /// let map = map.georeference([0.0, 0.0, 200.0, 100.0])?;
    /// let here = [52.25, 4.75];
    /// let [x, y] = map.position_of_wgs84(here)?;
    /// assert_eq!((x.round(), y.round()), (150.0, 50.0));
    /// let [north, east] = map.wgs84_at(x, y)?;
    /// assert!((north - here[0]).abs() < 1e-9 && (east - here[1]).abs() < 1e-9);
    /// # Ok::<(), tinker_pdf::geo::GeoError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`Self::place_at`]; when a geographic system is not
    /// understood; and [`GeoError::NoTransformation`] where the definition
    /// does not say the way.
    pub fn wgs84_at(&self, x: f64, y: f64) -> Result<[f64; 2], GeoError> {
        let [latitude, longitude] = self.place_at(x, y)?.map(to_radians);
        let there = self.system()?.datum().to_wgs84(Position {
            latitude,
            longitude,
            height: 0.0,
        });
        let there = there.ok_or(GeoError::NoTransformation)?;
        Ok(on_the_globe(
            [there.latitude, there.longitude].map(to_degrees),
        ))
    }

    /// Where the place at a latitude and a longitude on WGS 84 is shown, on
    /// the box or off it: what [`Self::wgs84_at`] undoes.
    ///
    /// # Errors
    ///
    /// Those of [`Self::wgs84_at`].
    pub fn position_of_wgs84(&self, place: [f64; 2]) -> Result<[f64; 2], GeoError> {
        if !is_place(place) {
            return Err(GeoError::OffTheMap);
        }
        let datum = self.system()?.datum();
        let [latitude, longitude] = place.map(to_radians);
        // The map's places lie on its own ellipsoid, and this one at whatever
        // height over WGS 84's leaves it there.
        let mut height = 0.0;
        let mut found = [latitude, longitude];
        for _ in 0..PASSES {
            let there = datum.from_wgs84(Position {
                latitude,
                longitude,
                height,
            });
            let there = there.ok_or(GeoError::NoTransformation)?;
            found = [there.latitude, there.longitude];
            height -= there.height;
        }
        self.position_of(on_the_globe(found.map(to_degrees)))
    }

    fn is_geographic(&self) -> bool {
        matches!(self.projected, Err(GeoError::Geographic))
    }

    fn projected(&self) -> Result<&Affine, GeoError> {
        self.projected.as_ref().map_err(Clone::clone)
    }

    fn system(&self) -> Result<&System, GeoError> {
        self.system.as_ref().map_err(Clone::clone)
    }
}

/// Whether there is such a latitude and such a longitude.
fn is_place([latitude, longitude]: [f64; 2]) -> bool {
    latitude.abs() <= POLE && longitude.is_finite()
}

/// The same place, its longitude within half a turn of nought.
fn on_the_globe([latitude, longitude]: [f64; 2]) -> [f64; 2] {
    let half = TURN / 2.0;
    let within = if longitude.abs() <= half {
        longitude
    } else {
        longitude - TURN * (longitude / TURN).round()
    };
    [latitude.clamp(-POLE, POLE), within.clamp(-half, half)]
}

/// An affine map of the plane, about a point of the map, the middle of the
/// points it was fitted to: `to + linear · (point − from)`. What it is far
/// from, such as a grid's origin, costs it no figures.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine {
    from: [f64; 2],
    to: [f64; 2],
    /// By rows.
    linear: [[f64; 2]; 2],
}

impl Affine {
    /// The affine that takes each of `points` nearest to the one of `images`
    /// at its index, by least squares. `None` for fewer than three, for points
    /// on one line and for numbers that are not finite.
    fn fit(points: &[[f64; 2]], images: &[[f64; 2]]) -> Option<Affine> {
        let count = points.len().min(images.len());
        if count < 3 {
            return None;
        }
        let (points, images) = (points.get(..count)?, images.get(..count)?);
        let (from, to) = (middle(points), middle(images));
        // The spread of the points, and how the images go with it.
        let mut spread = [[0.0; 2]; 2];
        let mut along = [[0.0; 2]; 2];
        for (point, image) in points.iter().zip(images) {
            let point = [point[0] - from[0], point[1] - from[1]];
            let image = [image[0] - to[0], image[1] - to[1]];
            for column in 0..2 {
                for row in 0..2 {
                    spread[row][column] += point[row] * point[column];
                    along[row][column] += image[row] * point[column];
                }
            }
        }
        let inverse = inverted(spread)?;
        let linear = [0, 1].map(|row| {
            [0, 1].map(|column| {
                along[row][0] * inverse[0][column] + along[row][1] * inverse[1][column]
            })
        });
        let affine = Affine { from, to, linear };
        let numbers = [from, to, linear[0], linear[1]];
        numbers
            .as_flattened()
            .iter()
            .all(|number| number.is_finite())
            .then_some(affine)
    }

    /// What `/PCSM` states: three numbers for each of `x`, `y`, `z` and 1,
    /// which a position in the unit square, a row, stands before. `None` for
    /// one that flattens the map onto a line.
    fn of_matrix(matrix: &[f64; 12], corner: [f64; 2], sides: [f64; 2]) -> Option<Affine> {
        let [m0, m1, _, m3, m4, _, _, _, _, m9, m10, _] = *matrix;
        let [width, height] = sides;
        let linear = [[m0 / width, m3 / height], [m1 / width, m4 / height]];
        let sound = matrix.iter().all(|number| number.is_finite()) && inverted(linear).is_some();
        sound.then_some(Affine {
            from: corner,
            to: [m9, m10],
            linear,
        })
    }

    fn forward(&self, point: [f64; 2]) -> [f64; 2] {
        applied(self.linear, point, self.from, self.to)
    }

    fn inverse(&self, image: [f64; 2]) -> Option<[f64; 2]> {
        let linear = inverted(self.linear)?;
        Some(applied(linear, image, self.to, self.from))
    }

    /// Whether a map with these latitudes and longitudes has its east on the
    /// left of its north.
    fn is_mirrored(&self) -> bool {
        let [[a, b], [c, d]] = self.linear;
        a * d > b * c
    }
}

/// `to + linear · (point − from)`.
fn applied(linear: [[f64; 2]; 2], point: [f64; 2], from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let point = [point[0] - from[0], point[1] - from[1]];
    [0, 1].map(|row| to[row] + linear[row][0] * point[0] + linear[row][1] * point[1])
}

/// The mean of `points`.
fn middle(points: &[[f64; 2]]) -> [f64; 2] {
    let count = points.len() as f64;
    let mut sum = [0.0; 2];
    for point in points {
        sum[0] += point[0];
        sum[1] += point[1];
    }
    [sum[0] / count, sum[1] / count]
}

/// The inverse of `[[a, b], [c, d]]`; `None` where it flattens the plane onto
/// a line ([`FLAT`]).
fn inverted([[a, b], [c, d]]: [[f64; 2]; 2]) -> Option<[[f64; 2]; 2]> {
    // The product of its two stretches, and the sum of their squares.
    let determinant = a * d - b * c;
    let squares = a * a + b * b + c * c + d * d;
    (determinant.abs() > FLAT * squares).then(|| {
        [
            [d / determinant, -b / determinant],
            [-c / determinant, a / determinant],
        ]
    })
}
