//! A coordinate system's definition, read from well-known text.
//!
//! Sources: OGC 01-009, *Coordinate Transformation Services*, 2001, clause 7,
//! for the older text (`GEOGCS`, `PROJCS`, `COMPD_CS`, `TOWGS84`) and 10.6.1
//! for its projections' parameters; OGC 18-010r7, *Geographic information —
//! Well-known text representation of coordinate reference systems* (ISO
//! 19162), for the newer (`GEOGCRS`, `PROJCRS`, `BOUNDCRS`, `COMPOUNDCRS`) and
//! annex F for its methods' and parameters' names and codes.
//!
//! The text is read where it lies: nothing is copied out of it, and what a
//! definition holds beyond what a map needs, an axis's name, an extent, a
//! remark, is read past. Every reading goes over the text a bounded number of
//! times for each clause it lies inside, of which there are at most
//! [`DEEPEST`].

use super::{half_turn, Ellipsoid, Method, Position, Projection, SevenParameters, FRAC_PI_2, PI};
use crate::{abs, to_radians};

/// The most clauses inside one another. The standards' own grammar goes no
/// deeper than a dozen.
const DEEPEST: usize = 32;

/// Metres in a metre and radians in the units angles are stated in.
const METRE: f64 = 1.0;
const DEGREE: f64 = 0.017_453_292_519_943_295;
const GRAD: f64 = 0.015_707_963_267_948_967;

/// Why a definition gives no [`System`]. What is named in the text is named as
/// the text has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WktError<'a> {
    /// The text is not well-known text from this byte on: a bracket or a
    /// quotation mark never closed or never opened, an item missing between
    /// two commas, anything after the definition, or a clause inside more
    /// others than any definition has.
    Malformed {
        /// The byte, counted from zero.
        at: usize,
    },
    /// The definition is of a system without latitudes and longitudes of the
    /// earth, by its keyword: a geocentric one, a vertical, an engineering.
    Kind(&'a str),
    /// The definition has not this clause, which it needs.
    Missing(&'static str),
    /// The projection, by its name, is not one of [`Method`]'s.
    Projection(&'a str),
    /// The projection needs this parameter, and the definition has not stated
    /// it.
    Unstated(&'static str),
    /// The definition states this parameter, which would change the map and is
    /// not one of its projection's, or states it twice over.
    Parameter(&'a str),
    /// The numbers of this clause, by its keyword, are missing or make no
    /// ellipsoid, no unit, no meridian or no map.
    Number(&'a str),
}

impl core::fmt::Display for WktError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WktError::Malformed { at } => {
                write!(f, "the text is not a definition from byte {at} on")
            }
            WktError::Kind(word) => {
                write!(f, "a {word} has no latitudes and longitudes")
            }
            WktError::Missing(word) => write!(f, "the definition has no {word}"),
            WktError::Projection(name) => write!(f, "the projection {name} is not supported"),
            WktError::Unstated(name) => write!(f, "the projection's {name} is not stated"),
            WktError::Parameter(name) => {
                write!(f, "the projection has no use for the {name} stated")
            }
            WktError::Number(word) => write!(f, "the numbers of the {word} are not usable"),
        }
    }
}

impl core::error::Error for WktError<'_> {}

/// A coordinate system a definition states: latitudes and longitudes on a
/// datum, or a map's coordinates over one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    datum: Datum,
    projection: Option<Projection>,
    /// What one of its coordinates is: radians, or a map's metres.
    unit: f64,
    /// 1 where a coordinate grows east or north, and -1 where the definition's
    /// axis says it grows west or south.
    toward: [f64; 2],
}

/// The body a system's latitudes and longitudes lie on, and how it lies about
/// WGS 84's, where the definition says so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Datum {
    ellipsoid: Ellipsoid,
    /// Radians east of Greenwich.
    prime_meridian: f64,
    to_wgs84: Option<SevenParameters>,
}

impl System {
    /// The system `text` defines.
    ///
    /// Two systems in one, a map's coordinates and a height's, are read for
    /// the first. A definition by a code alone names no numbers and is not
    /// well-known text.
    ///
    /// # Errors
    ///
    /// [`WktError`], by the first thing that keeps the definition from being
    /// understood.
    pub fn parse(text: &str) -> Result<System, WktError<'_>> {
        whole(text).map_err(|at| WktError::Malformed { at })?;
        let Some(Item::Clause(clause)) = Items(text).next() else {
            return Err(WktError::Malformed { at: 0 });
        };
        system(clause)
    }

    /// The datum its latitudes and longitudes are on.
    #[must_use]
    pub fn datum(&self) -> &Datum {
        &self.datum
    }

    /// The projection its coordinates are a map's by; `None` where they are
    /// the longitude and the latitude themselves.
    #[must_use]
    pub fn projection(&self) -> Option<&Projection> {
        self.projection.as_ref()
    }

    /// What one of its coordinates is: metres for a map's, radians for a
    /// longitude and a latitude.
    #[must_use]
    pub fn unit(&self) -> f64 {
        self.unit
    }

    /// The latitude and the longitude, in radians, of the place whose
    /// coordinates these are, the longitude east of the datum's prime
    /// meridian.
    ///
    /// The coordinate that runs along a parallel is first, an easting or a
    /// longitude, and the one that runs along a meridian second, whatever the
    /// order the definition lists its axes in. `None` for coordinates that are
    /// of no place.
    #[must_use]
    pub fn place(&self, coordinates: [f64; 2]) -> Option<[f64; 2]> {
        let [x, y] = [
            coordinates[0] * self.toward[0],
            coordinates[1] * self.toward[1],
        ];
        match &self.projection {
            Some(projection) => projection.inverse([x * self.unit, y * self.unit]),
            None => {
                let [latitude, longitude] = [radians(y, self.unit), x * self.unit];
                let sound = longitude.is_finite() && (-FRAC_PI_2..=FRAC_PI_2).contains(&latitude);
                sound.then(|| [latitude, half_turn(longitude)])
            }
        }
    }

    /// The coordinates of the place at a latitude and a longitude, as
    /// [`Self::place`] takes them. `None` for a place the map does not hold.
    #[must_use]
    pub fn coordinates(&self, [latitude, longitude]: [f64; 2]) -> Option<[f64; 2]> {
        let [x, y] = match &self.projection {
            Some(projection) => projection.forward(latitude, longitude)?,
            None => {
                let sound = longitude.is_finite() && (-FRAC_PI_2..=FRAC_PI_2).contains(&latitude);
                sound.then(|| [half_turn(longitude), latitude])?
            }
        };
        Some([
            x * self.toward[0] / self.unit,
            y * self.toward[1] / self.unit,
        ])
    }
}

impl Datum {
    /// The figure of the earth it is on.
    #[must_use]
    pub fn ellipsoid(&self) -> &Ellipsoid {
        &self.ellipsoid
    }

    /// Where its longitudes are counted from, in radians east of Greenwich.
    #[must_use]
    pub fn prime_meridian(&self) -> f64 {
        self.prime_meridian
    }

    /// How a place goes from this datum to WGS 84, as the definition states;
    /// `None` where it states nothing. A definition on WGS 84 itself moves
    /// nothing.
    #[must_use]
    pub fn transformation(&self) -> Option<&SevenParameters> {
        self.to_wgs84.as_ref()
    }

    /// `position`, its longitude from this datum's prime meridian, on WGS 84,
    /// its longitude from Greenwich; `None` where the definition does not
    /// state how.
    #[must_use]
    pub fn to_wgs84(&self, position: Position) -> Option<Position> {
        let moved = self.to_wgs84?.apply(self.ellipsoid.geocentric(Position {
            longitude: position.longitude + self.prime_meridian,
            ..position
        }));
        Some(Ellipsoid::WGS84.geodetic(moved))
    }

    /// The position [`Self::to_wgs84`] takes to `position`.
    #[must_use]
    pub fn from_wgs84(&self, position: Position) -> Option<Position> {
        let moved = self
            .to_wgs84?
            .unapply(Ellipsoid::WGS84.geocentric(position));
        let there = self.ellipsoid.geodetic(moved);
        Some(Position {
            longitude: half_turn(there.longitude - self.prime_meridian),
            ..there
        })
    }
}

/// The system a definition's outermost clause is, or the map part of the ones
/// it holds.
fn system<'a>(mut clause: Clause<'a>) -> Result<System, WktError<'a>> {
    let mut stated = None;
    // Every pass goes on to a clause inside this one.
    loop {
        if clause.is(&["COMPD_CS", "COMPOUNDCRS"]) {
            clause = clause
                .clauses()
                .find(|part| part.is(GEOGRAPHIC) || part.is(PROJECTED) || part.is(OTHERS_IN_ONE))
                .ok_or(WktError::Kind(clause.word))?;
        } else if clause.is(&["BOUNDCRS"]) {
            stated = abridged(clause)?;
            clause = clause
                .find(&["SOURCECRS"])
                .and_then(|source| source.clauses().next())
                .ok_or(WktError::Missing("SOURCECRS"))?;
        } else {
            break;
        }
    }

    let mut system = if clause.is(PROJECTED) {
        projected(clause)?
    } else if clause.is(GEOGRAPHIC) {
        let (datum, unit) = geographic(clause)?;
        System {
            datum,
            projection: None,
            unit: unit.unwrap_or(DEGREE),
            toward: toward(clause),
        }
    } else {
        return Err(WktError::Kind(clause.word));
    };
    if stated.is_some() {
        system.datum.to_wgs84 = stated;
    }
    Ok(system)
}

const GEOGRAPHIC: &[&str] = &[
    "GEOGCS",
    "GEOGCRS",
    "GEOGRAPHICCRS",
    "GEODCRS",
    "GEODETICCRS",
];
const PROJECTED: &[&str] = &["PROJCS", "PROJCRS", "PROJECTEDCRS"];
const OTHERS_IN_ONE: &[&str] = &["COMPD_CS", "COMPOUNDCRS", "BOUNDCRS"];
const BASES: &[&str] = &["GEOGCS", "BASEGEOGCRS", "BASEGEODCRS"];
const ANGLES: &[&str] = &["ANGLEUNIT", "UNIT"];
const LENGTHS: &[&str] = &["LENGTHUNIT", "UNIT"];

/// The datum of a system of latitudes and longitudes, and the unit of its
/// angles, in radians, where it says one.
fn geographic<'a>(clause: Clause<'a>) -> Result<(Datum, Option<f64>), WktError<'a>> {
    // 18-010r7, 14: a system derived from another, a turned pole's, has
    // latitudes that are not the earth's.
    if let Some(derived) = clause.find(&["DERIVINGCONVERSION"]) {
        return Err(WktError::Kind(derived.word));
    }
    // 18-010r7, 8.3: a geodetic system's coordinates may be metres from the
    // earth's centre.
    if let Some(axes) = clause.find(&["CS"]) {
        if !matches!(axes.items().next(), Some(Item::Word(kind)) if kind.eq_ignore_ascii_case("ellipsoidal"))
        {
            return Err(WktError::Kind(clause.word));
        }
    }

    let unit = match unit(clause, ANGLES)? {
        Some(unit) => Some(unit),
        None => axis_unit(clause, ANGLES)?,
    };
    let unit = unit.map(exact);

    let datum = clause
        .find(&["DATUM", "GEODETICDATUM", "TRF", "ENSEMBLE"])
        .ok_or(WktError::Missing("DATUM"))?;
    let figure = datum
        .find(&["SPHEROID", "ELLIPSOID"])
        .ok_or(WktError::Missing("SPHEROID"))?;
    let metres = self::unit(figure, LENGTHS)?.unwrap_or(METRE);
    let ellipsoid = figure
        .number(1)
        .zip(figure.number(2))
        .and_then(|(long, inverse)| Ellipsoid::new(long * metres, inverse))
        .ok_or(WktError::Number(figure.word))?;

    // 18-010r7, 8.2.2 d): in its own unit, else the system's, else degrees.
    let prime_meridian = match clause.find(&["PRIMEM", "PRIMEMERIDIAN"]) {
        None => 0.0,
        Some(meridian) => {
            let own = self::unit(meridian, ANGLES)?.map(exact).or(unit);
            meridian
                .number(1)
                .map(|east| east * own.unwrap_or(DEGREE))
                .filter(|east| abs(*east) <= PI)
                .ok_or(WktError::Number(meridian.word))?
        }
    };

    let to_wgs84 = match datum.find(&["TOWGS84"]) {
        Some(stated) => Some(seven(stated)?),
        None => is_wgs84(datum).then(SevenParameters::default),
    };
    let datum = Datum {
        ellipsoid,
        prime_meridian,
        to_wgs84,
    };
    Ok((datum, unit))
}

/// A map's system.
fn projected<'a>(clause: Clause<'a>) -> Result<System, WktError<'a>> {
    let base = clause.find(BASES).ok_or(WktError::Missing("GEOGCS"))?;
    let (datum, angle) = geographic(base)?;
    let metres = match unit(clause, LENGTHS)? {
        Some(unit) => unit,
        None => axis_unit(clause, LENGTHS)?.unwrap_or(METRE),
    };

    // The newer text has the projection in a clause of its own, its numbers
    // without a unit in degrees and metres (18-010r7, 9.3.4); the older has it
    // among the system's, in the system's own units (01-009, 7.3.15).
    let (holder, angle, length) = match clause.find(&["CONVERSION"]) {
        Some(conversion) => (conversion, DEGREE, METRE),
        None => (clause, angle.unwrap_or(DEGREE), metres),
    };
    let method = holder
        .find(&["METHOD", "PROJECTION"])
        .ok_or(WktError::Missing("PROJECTION"))?;
    let stated = Stated::read(holder, angle, length)?;
    let on_a_sphere = clause
        .find(&["EXTENSION"])
        .is_some_and(|extension| extension.inside.contains("+nadgrids=@null"));
    let method = stated.method(method, on_a_sphere)?;
    let shift = [Part::Easting, Part::Northing].map(|part| stated.value(part).unwrap_or(0.0));
    let projection =
        Projection::new(datum.ellipsoid, method, shift).ok_or(WktError::Number(holder.word))?;

    // The south-orientated map's coordinates grow west and south as they are.
    let toward = match method {
        Method::TransverseMercator { south: true, .. } => [1.0; 2],
        _ => toward(clause),
    };
    Ok(System {
        datum,
        projection: Some(projection),
        unit: metres,
        toward,
    })
}

/// Which way each coordinate grows, by the axes the definition lists: one
/// along a parallel and one along a meridian. Two along meridians are a polar
/// map's, which point every way there is, and say nothing of a sign.
fn toward(clause: Clause<'_>) -> [f64; 2] {
    let mut along = [None; 2];
    for axis in clause.clauses().filter(|part| part.is(&["AXIS"])) {
        let Some(Item::Word(way)) = axis.items().nth(1) else {
            continue;
        };
        let (which, sign) = match () {
            () if way.eq_ignore_ascii_case("east") => (0, 1.0),
            () if way.eq_ignore_ascii_case("west") => (0, -1.0),
            () if way.eq_ignore_ascii_case("north") => (1, 1.0),
            () if way.eq_ignore_ascii_case("south") => (1, -1.0),
            () => continue,
        };
        if along[which].replace(sign).is_some() {
            return [1.0; 2];
        }
    }
    match along {
        [Some(east), Some(north)] => [east, north],
        _ => [1.0; 2],
    }
}

/// The parameters of a `TOWGS84` clause: metres, seconds of arc and parts in a
/// million, the first three or six of them where the rest are zero (01-009,
/// 7.3.18).
fn seven<'a>(clause: Clause<'a>) -> Result<SevenParameters, WktError<'a>> {
    let mut stated = [0.0; 7];
    let mut count = 0;
    for item in clause.items() {
        let number = match item {
            Item::Word(word) => number(word),
            _ => None,
        };
        let place = stated.get_mut(count);
        let (Some(place), Some(number)) = (place, number) else {
            return Err(WktError::Number(clause.word));
        };
        *place = number;
        count += 1;
    }
    if !matches!(count, 3 | 6 | 7) {
        return Err(WktError::Number(clause.word));
    }
    let [x, y, z, about_x, about_y, about_z, parts] = stated;
    moving([x, y, z], [about_x, about_y, about_z], parts * 1e-6)
        .ok_or(WktError::Number(clause.word))
}

/// A transformation from metres, seconds of arc and a part of one; `None` for
/// one that turns or grows the earth by more than a hundredth, which is of no
/// datum.
fn moving(shift: [f64; 3], seconds: [f64; 3], growth: f64) -> Option<SevenParameters> {
    let turn = seconds.map(|seconds| to_radians(seconds / 3600.0));
    let small = abs(growth) <= 0.01 && turn.iter().all(|turn| abs(*turn) <= 0.01);
    small.then_some(SevenParameters {
        shift,
        turn,
        growth,
    })
}

/// How a bound system's places go to WGS 84: by the transformation it states,
/// where that goes to WGS 84 and is by three or seven parameters. A grid of
/// differences is a file of its own, and moves nothing here.
fn abridged<'a>(clause: Clause<'a>) -> Result<Option<SevenParameters>, WktError<'a>> {
    let target = clause
        .find(&["TARGETCRS"])
        .and_then(|target| target.clauses().next())
        .ok_or(WktError::Missing("TARGETCRS"))?;
    let reached = target
        .find(&["DATUM", "GEODETICDATUM", "TRF", "ENSEMBLE"])
        .is_some_and(is_wgs84);
    let stated = clause
        .find(&["ABRIDGEDTRANSFORMATION"])
        .ok_or(WktError::Missing("ABRIDGEDTRANSFORMATION"))?;
    let method = stated
        .find(&["METHOD", "PROJECTION"])
        .ok_or(WktError::Missing("METHOD"))?;
    let name = method.name().unwrap_or("");
    let by = |begins: &str, codes: [u32; 2]| {
        starts(name, begins) || method.code().is_some_and(|code| codes.contains(&code))
    };
    // 18-010r7, F.4. A coordinate frame turns the axes, so its angles have the
    // other sign.
    let sign = if by("coordinateframe", [1032, 9607]) {
        -1.0
    } else if by("positionvector", [1033, 9606]) || by("geocentrictranslation", [1031, 9603]) {
        1.0
    } else {
        return Ok(None);
    };
    if !reached {
        return Ok(None);
    }

    let mut found = [None; 7];
    for parameter in stated.clauses().filter(|part| part.is(&["PARAMETER"])) {
        let name = parameter.name().unwrap_or("");
        let place = TRANSFORMING
            .iter()
            .position(|(names, _)| names.iter().any(|known| same(name, known)))
            .or_else(|| {
                let code = parameter.code()?;
                TRANSFORMING.iter().position(|(_, known)| *known == code)
            })
            .ok_or(WktError::Parameter(name))?;
        let value = parameter
            .number(1)
            .ok_or(WktError::Number(parameter.word))?;
        if found[place].replace(value).is_some() {
            return Err(WktError::Parameter(name));
        }
    }
    // 18-010r7, 20.2.3: metres, seconds of arc, and a scale that is one where
    // nothing grows.
    let [x, y, z, about_x, about_y, about_z, scale] = found;
    let (Some(x), Some(y), Some(z)) = (x, y, z) else {
        return Err(WktError::Unstated("X-axis, Y-axis and Z-axis translation"));
    };
    let turn = [about_x, about_y, about_z].map(|turn| turn.unwrap_or(0.0) * sign);
    moving([x, y, z], turn, scale.unwrap_or(1.0) - 1.0)
        .map(Some)
        .ok_or(WktError::Number(stated.word))
}

/// The parameters of a transformation, in the order [`seven`] has them:
/// 18-010r7, F.5.
const TRANSFORMING: [(&[&str], u32); 7] = [
    (&["xaxistranslation", "dx", "tx"], 8605),
    (&["yaxistranslation", "dy", "ty"], 8606),
    (&["zaxistranslation", "dz", "tz"], 8607),
    (&["xaxisrotation", "rx"], 8608),
    (&["yaxisrotation", "ry"], 8609),
    (&["zaxisrotation", "rz"], 8610),
    (&["scaledifference", "ds"], 8611),
];

/// Whether a datum's clause names WGS 84, in any of the spellings the two
/// standards and their writers have.
fn is_wgs84(datum: Clause<'_>) -> bool {
    datum.name().is_some_and(|name| {
        ["wgs84", "wgs1984", "dwgs1984", "wgs84ensemble"]
            .iter()
            .any(|known| same(name, known))
            || starts(name, "worldgeodeticsystem1984")
            || starts(name, "worldgeodeticsystemof1984")
    })
}

/// What a parameter of a projection says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Latitude,
    Longitude,
    Scale,
    Easting,
    Northing,
    Parallel,
    SecondParallel,
    Azimuth,
    Rectified,
    LatitudeOfFirst,
    LongitudeOfFirst,
    LatitudeOfSecond,
    LongitudeOfSecond,
    /// The ellipsoid's axes, which the system's own override (01-009, 10.6.1).
    Figure,
}

const PARTS: [Part; 14] = [
    Part::Latitude,
    Part::Longitude,
    Part::Scale,
    Part::Easting,
    Part::Northing,
    Part::Parallel,
    Part::SecondParallel,
    Part::Azimuth,
    Part::Rectified,
    Part::LatitudeOfFirst,
    Part::LongitudeOfFirst,
    Part::LatitudeOfSecond,
    Part::LongitudeOfSecond,
    Part::Figure,
];

impl Part {
    /// The part a parameter states: by its name, or by its code where its name
    /// is not known.
    fn of(parameter: Clause<'_>) -> Option<Part> {
        let name = parameter.name().unwrap_or("");
        let named = |part: &Part| part.known().0.iter().any(|known| same(name, known));
        PARTS.into_iter().find(named).or_else(|| {
            let code = parameter.code()?;
            PARTS
                .into_iter()
                .find(|part| part.known().1.contains(&code))
        })
    }

    /// The names it goes by, their letters and digits alone, and its codes:
    /// 01-009, 10.6.1; 18-010r7, F.3; and what writers of the older text call
    /// the parameters neither names.
    fn known(self) -> (&'static [&'static str], &'static [u32]) {
        match self {
            Part::Latitude => (
                &[
                    "latitudeoforigin",
                    "latitudeofnaturalorigin",
                    "latitudeoffalseorigin",
                    "latitudeofcenter",
                    "latitudeofcentre",
                    "latitudeofprojectioncenter",
                    "latitudeofprojectioncentre",
                ],
                &[8801, 8811, 8821],
            ),
            Part::Longitude => (
                &[
                    "centralmeridian",
                    "longitudeoforigin",
                    "longitudeofnaturalorigin",
                    "longitudeoffalseorigin",
                    "longitudeofcenter",
                    "longitudeofcentre",
                    "longitudeofprojectioncenter",
                    "longitudeofprojectioncentre",
                    "straightverticallongitudefrompole",
                ],
                &[8802, 8812, 8822],
            ),
            Part::Scale => (
                &[
                    "scalefactor",
                    "scalefactoratnaturalorigin",
                    "scalefactoroninitialline",
                ],
                &[8805, 8815],
            ),
            Part::Easting => (
                &[
                    "falseeasting",
                    "fe",
                    "eastingatfalseorigin",
                    "eastingatprojectioncenter",
                    "eastingatprojectioncentre",
                ],
                &[8806, 8816, 8826],
            ),
            Part::Northing => (
                &[
                    "falsenorthing",
                    "fn",
                    "northingatfalseorigin",
                    "northingatprojectioncenter",
                    "northingatprojectioncentre",
                ],
                &[8807, 8817, 8827],
            ),
            Part::Parallel => (
                &[
                    "standardparallel1",
                    "standardparallel",
                    "latitudeof1ststandardparallel",
                    "latitudeofstandardparallel",
                ],
                &[8823],
            ),
            Part::SecondParallel => (
                &["standardparallel2", "latitudeof2ndstandardparallel"],
                &[8824],
            ),
            Part::Azimuth => (&["azimuth", "azimuthofinitialline"], &[8813]),
            Part::Rectified => (
                &[
                    "rectifiedgridangle",
                    "anglefromrectifiedtoskewgrid",
                    "xyplanerotation",
                ],
                &[8814],
            ),
            Part::LatitudeOfFirst => (&["latitudeof1stpoint", "latitudeofpoint1"], &[]),
            Part::LongitudeOfFirst => (&["longitudeof1stpoint", "longitudeofpoint1"], &[]),
            Part::LatitudeOfSecond => (&["latitudeof2ndpoint", "latitudeofpoint2"], &[]),
            Part::LongitudeOfSecond => (&["longitudeof2ndpoint", "longitudeofpoint2"], &[]),
            Part::Figure => (&["semimajor", "semiminor"], &[]),
        }
    }

    /// What it is called where a definition leaves it out.
    fn name(self) -> &'static str {
        match self {
            Part::Latitude => "latitude_of_origin",
            Part::Longitude => "central_meridian",
            Part::Scale => "scale_factor",
            Part::Easting => "false_easting",
            Part::Northing => "false_northing",
            Part::Parallel => "standard_parallel_1",
            Part::SecondParallel => "standard_parallel_2",
            Part::Azimuth => "azimuth",
            Part::Rectified => "rectified_grid_angle",
            Part::LatitudeOfFirst => "latitude_of_point_1",
            Part::LongitudeOfFirst => "longitude_of_point_1",
            Part::LatitudeOfSecond => "latitude_of_point_2",
            Part::LongitudeOfSecond => "longitude_of_point_2",
            Part::Figure => "semi_major",
        }
    }
}

/// A projection as definitions name them, which is not quite [`Method`]'s
/// variants: some names are of one of two, by the parameters they come with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    TransverseMercator,
    TransverseMercatorSouth,
    Lambert,
    LambertOnTwo,
    Albers,
    EquidistantConic,
    Mercator,
    MercatorOnSphere,
    PolarStereographic,
    NorthPole,
    SouthPole,
    Stereographic,
    DoubleStereographic,
    LambertAzimuthal,
    ObliqueFromEquator,
    ObliqueFromCentre,
    ObliqueThroughPoints,
    Polyconic,
    Cassini,
    CylindricalEqualArea,
    Sinusoidal,
}

/// The names each projection goes by, their letters and digits alone, and its
/// codes: 01-009, 10.6.1; 18-010r7, F.2; and the names writers of the older
/// text give the projections neither lists.
const KNOWN: &[(Kind, &[&str], &[u32])] = &[
    (
        Kind::TransverseMercator,
        &[
            "transversemercator",
            "transversemercator3d",
            "gausskruger",
            "gaussboaga",
            "tm",
        ],
        &[9807],
    ),
    (
        Kind::TransverseMercatorSouth,
        &[
            "transversemercatorsouthorientated",
            "transversemercatorsouthoriented",
            "gaussconform",
        ],
        &[9808],
    ),
    (
        Kind::Lambert,
        &[
            "lambertconformalconic",
            "lambertconicconformal",
            "lcc",
            "lambertconformalconic1sp",
            "lambertconicconformal1sp",
        ],
        &[9801],
    ),
    (
        Kind::LambertOnTwo,
        &["lambertconformalconic2sp", "lambertconicconformal2sp"],
        &[9802],
    ),
    (
        Kind::Albers,
        &["albers", "albersequalarea", "albersconicequalarea"],
        &[9822],
    ),
    (Kind::EquidistantConic, &["equidistantconic"], &[]),
    (
        Kind::Mercator,
        &[
            "mercator",
            "mercator1sp",
            "mercator2sp",
            "mercatorvarianta",
            "mercatorvariantb",
        ],
        &[9804, 9805],
    ),
    (
        Kind::MercatorOnSphere,
        &[
            "mercatorauxiliarysphere",
            "popularvisualisationpseudomercator",
            "popularvisualizationpseudomercator",
        ],
        &[],
    ),
    (
        Kind::PolarStereographic,
        &[
            "polarstereographic",
            "polarstereographicvarianta",
            "polarstereographicvariantb",
        ],
        &[],
    ),
    (Kind::NorthPole, &["stereographicnorthpole"], &[]),
    (Kind::SouthPole, &["stereographicsouthpole"], &[]),
    (Kind::Stereographic, &["stereographic"], &[]),
    (
        Kind::DoubleStereographic,
        &["obliquestereographic", "doublestereographic"],
        &[9809],
    ),
    (
        Kind::LambertAzimuthal,
        &["lambertazimuthalequalarea", "lambertequalarea", "laea"],
        &[9820],
    ),
    (
        Kind::ObliqueFromEquator,
        &[
            "hotineobliquemercator",
            "hotineobliquemercatorvarianta",
            "hotineobliquemercatorazimuthnaturalorigin",
            "rectifiedskeworthomorphicnaturalorigin",
        ],
        &[9812],
    ),
    (
        Kind::ObliqueFromCentre,
        &[
            "obliquemercator",
            "hotineobliquemercatorvariantb",
            "hotineobliquemercatorazimuthcenter",
            "rectifiedskeworthomorphiccenter",
        ],
        &[9815],
    ),
    (
        Kind::ObliqueThroughPoints,
        &["hotineobliquemercatortwopointnaturalorigin"],
        &[],
    ),
    (
        Kind::Polyconic,
        &["polyconic", "americanpolyconic"],
        &[9818],
    ),
    (Kind::Cassini, &["cassini", "cassinisoldner"], &[9806]),
    (
        Kind::CylindricalEqualArea,
        &["cylindricalequalarea", "lambertcylindricalequalarea"],
        &[],
    ),
    (Kind::Sinusoidal, &["sinusoidal"], &[]),
];

/// The parameters a definition states for its projection, in radians and
/// metres, each with its name in the text.
struct Stated<'a> {
    values: [Option<(f64, &'a str)>; PARTS.len()],
}

impl<'a> Stated<'a> {
    /// The parameters among `holder`'s clauses, those without a unit of their
    /// own in `angle`s and `length`s.
    fn read(holder: Clause<'a>, angle: f64, length: f64) -> Result<Stated<'a>, WktError<'a>> {
        let mut values = [None; PARTS.len()];
        for parameter in holder.clauses().filter(|part| part.is(&["PARAMETER"])) {
            let name = parameter.name().unwrap_or("");
            let number = parameter
                .number(1)
                .ok_or(WktError::Number(parameter.word))?;
            let Some(part) = Part::of(parameter) else {
                if number == 0.0 {
                    continue;
                }
                return Err(WktError::Parameter(name));
            };
            let value = match part {
                Part::Figure => continue,
                Part::Scale => number * unit(parameter, &["SCALEUNIT", "UNIT"])?.unwrap_or(1.0),
                Part::Easting | Part::Northing => {
                    number * unit(parameter, LENGTHS)?.unwrap_or(length)
                }
                _ => radians(number, unit(parameter, ANGLES)?.map_or(angle, exact)),
            };
            // Said twice, it is said the same.
            if let Some((before, _)) = values[part as usize].replace((value, name)) {
                if before != value {
                    return Err(WktError::Parameter(name));
                }
            }
        }
        Ok(Stated { values })
    }

    /// What the definition says `part` is; `None` where it says nothing.
    fn value(&self, part: Part) -> Option<f64> {
        self.values[part as usize].map(|(value, _)| value)
    }

    fn needed(&self, part: Part) -> Result<f64, WktError<'a>> {
        self.value(part).ok_or(WktError::Unstated(part.name()))
    }

    /// The projection `method` names, by its parameters.
    fn method(&self, method: Clause<'a>, on_a_sphere: bool) -> Result<Method, WktError<'a>> {
        let name = method.name().unwrap_or("");
        let (kind, ..) = KNOWN
            .iter()
            .find(|(_, names, _)| names.iter().any(|known| same(name, known)))
            .or_else(|| {
                let code = method.code()?;
                KNOWN.iter().find(|(_, _, codes)| codes.contains(&code))
            })
            .ok_or(WktError::Projection(name))?;
        let kind = match *kind {
            Kind::Mercator if on_a_sphere => Kind::MercatorOnSphere,
            kind => kind,
        };

        use Part::{Azimuth, Latitude, Longitude, Parallel, Rectified, Scale, SecondParallel};
        let scale = self.value(Scale).unwrap_or(1.0);
        let (method, parts): (Method, &[Part]) = match kind {
            Kind::TransverseMercator | Kind::TransverseMercatorSouth => {
                // A scale less than nothing turns the map half about, which is
                // how some writers state a map orientated south.
                let south = (kind == Kind::TransverseMercatorSouth) != (scale < 0.0);
                let method = Method::TransverseMercator {
                    latitude: self.needed(Latitude)?,
                    longitude: self.needed(Longitude)?,
                    scale: abs(scale),
                    south,
                };
                (method, &[Latitude, Longitude, Scale])
            }
            Kind::Lambert | Kind::LambertOnTwo => {
                let latitude = self.value(Latitude);
                let first = self.value(Parallel);
                let second = self.value(SecondParallel);
                let parallels = match (first, second) {
                    (Some(first), Some(second)) => [first, second],
                    _ if kind == Kind::LambertOnTwo || second.is_some() => {
                        let lacking = if first.is_none() {
                            Parallel
                        } else {
                            SecondParallel
                        };
                        return Err(WktError::Unstated(lacking.name()));
                    }
                    _ => {
                        let one = first
                            .or(latitude)
                            .ok_or(WktError::Unstated(Latitude.name()))?;
                        [one; 2]
                    }
                };
                let alone = (parallels[0] == parallels[1]).then_some(parallels[0]);
                let method = Method::LambertConformalConic {
                    latitude: latitude
                        .or(alone)
                        .ok_or(WktError::Unstated(Latitude.name()))?,
                    longitude: self.needed(Longitude)?,
                    parallels,
                    scale,
                };
                (
                    method,
                    &[Latitude, Longitude, Parallel, SecondParallel, Scale],
                )
            }
            Kind::Albers | Kind::EquidistantConic => {
                let latitude = self.needed(Latitude)?;
                let longitude = self.needed(Longitude)?;
                let parallels = [self.needed(Parallel)?, self.needed(SecondParallel)?];
                let method = if kind == Kind::Albers {
                    Method::AlbersEqualArea {
                        latitude,
                        longitude,
                        parallels,
                    }
                } else {
                    Method::EquidistantConic {
                        latitude,
                        longitude,
                        parallels,
                    }
                };
                (method, &[Latitude, Longitude, Parallel, SecondParallel])
            }
            // 18-010r7, F.2: one form has the scale along the equator, the
            // other a parallel true to scale. Northings are the equator's
            // where no latitude is stated to count them from.
            Kind::Mercator => {
                let latitude = self.value(Latitude).unwrap_or(0.0);
                let longitude = self.needed(Longitude)?;
                match self.value(Parallel) {
                    Some(parallel) => (
                        Method::MercatorAtParallel {
                            latitude,
                            longitude,
                            parallel,
                        },
                        &[Latitude, Longitude, Parallel],
                    ),
                    None => (
                        Method::Mercator {
                            latitude,
                            longitude,
                            scale,
                        },
                        &[Latitude, Longitude, Scale],
                    ),
                }
            }
            Kind::MercatorOnSphere => {
                let longitude = self.needed(Longitude)?;
                (Method::MercatorOnSphere { longitude }, &[Longitude])
            }
            Kind::PolarStereographic | Kind::NorthPole | Kind::SouthPole => (
                self.polar(kind, scale)?,
                &[Latitude, Longitude, Parallel, Scale],
            ),
            Kind::Stereographic | Kind::DoubleStereographic => {
                let latitude = self.needed(Latitude)?;
                let longitude = self.needed(Longitude)?;
                let method = if kind == Kind::Stereographic {
                    Method::Stereographic {
                        latitude,
                        longitude,
                        scale,
                    }
                } else {
                    Method::DoubleStereographic {
                        latitude,
                        longitude,
                        scale,
                    }
                };
                (method, &[Latitude, Longitude, Scale])
            }
            Kind::LambertAzimuthal => {
                let method = Method::LambertAzimuthalEqualArea {
                    latitude: self.needed(Latitude)?,
                    longitude: self.needed(Longitude)?,
                };
                (method, &[Latitude, Longitude])
            }
            Kind::ObliqueFromEquator | Kind::ObliqueFromCentre => {
                let azimuth = self.needed(Azimuth)?;
                let method = Method::ObliqueMercator {
                    latitude: self.needed(Latitude)?,
                    longitude: self.needed(Longitude)?,
                    azimuth,
                    rectified: self.value(Rectified).unwrap_or(azimuth),
                    scale,
                    centred: kind == Kind::ObliqueFromCentre,
                };
                (method, &[Latitude, Longitude, Azimuth, Rectified, Scale])
            }
            Kind::ObliqueThroughPoints => {
                let method = Method::ObliqueMercatorThroughPoints {
                    latitude: self.needed(Latitude)?,
                    points: [
                        [
                            self.needed(Part::LatitudeOfFirst)?,
                            self.needed(Part::LongitudeOfFirst)?,
                        ],
                        [
                            self.needed(Part::LatitudeOfSecond)?,
                            self.needed(Part::LongitudeOfSecond)?,
                        ],
                    ],
                    scale,
                };
                let parts: &[Part] = &[
                    Latitude,
                    Part::LatitudeOfFirst,
                    Part::LongitudeOfFirst,
                    Part::LatitudeOfSecond,
                    Part::LongitudeOfSecond,
                    Scale,
                ];
                (method, parts)
            }
            Kind::Polyconic | Kind::Cassini => {
                let latitude = self.needed(Latitude)?;
                let longitude = self.needed(Longitude)?;
                let method = if kind == Kind::Polyconic {
                    Method::Polyconic {
                        latitude,
                        longitude,
                    }
                } else {
                    Method::CassiniSoldner {
                        latitude,
                        longitude,
                    }
                };
                (method, &[Latitude, Longitude])
            }
            Kind::CylindricalEqualArea => {
                let method = Method::CylindricalEqualArea {
                    parallel: self.needed(Parallel)?,
                    longitude: self.needed(Longitude)?,
                };
                (method, &[Parallel, Longitude])
            }
            Kind::Sinusoidal => {
                let longitude = self.needed(Longitude)?;
                (Method::Sinusoidal { longitude }, &[Longitude])
            }
        };
        self.nothing_but(parts)?;
        Ok(method)
    }

    /// A stereographic with a pole at its centre. The parallel true to scale
    /// is the standard parallel where one is stated, else the latitude of
    /// origin, which most definitions give as the pole itself and some as that
    /// parallel.
    fn polar(&self, kind: Kind, scale: f64) -> Result<Method, WktError<'a>> {
        let origin = self.value(Part::Latitude);
        let parallel = match (self.value(Part::Parallel), origin) {
            (Some(parallel), _) => parallel,
            (None, Some(origin)) => origin,
            (None, None) => return Err(WktError::Unstated(Part::Parallel.name())),
        };
        // What else says which pole it is: the projection's name, and the
        // origin beside a parallel, which can be nothing else.
        let named = match kind {
            Kind::NorthPole => parallel > 0.0,
            Kind::SouthPole => parallel < 0.0,
            _ => true,
        };
        let one = |origin: f64| {
            origin == parallel
                || abs(abs(origin) - FRAC_PI_2) <= 1e-9 && (origin > 0.0) == (parallel > 0.0)
        };
        if !named || !origin.is_none_or(one) {
            let stated =
                self.values[Part::Latitude as usize].or(self.values[Part::Parallel as usize]);
            return Err(WktError::Parameter(stated.map_or("", |(_, name)| name)));
        }
        Ok(Method::PolarStereographic {
            parallel,
            longitude: self.needed(Part::Longitude)?,
            scale,
        })
    }

    /// Whether every parameter stated is one of `parts` or a false coordinate,
    /// or changes nothing: a scale of one, and anything else of nothing.
    fn nothing_but(&self, parts: &[Part]) -> Result<(), WktError<'a>> {
        for part in PARTS {
            if parts.contains(&part) || matches!(part, Part::Easting | Part::Northing) {
                continue;
            }
            let neutral = if part == Part::Scale { 1.0 } else { 0.0 };
            match self.values[part as usize] {
                Some((value, name)) if value != neutral => {
                    return Err(WktError::Parameter(name));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// What one of the unit's is in radians, metres or parts of one, by the first
/// of `clause`'s own that `words` name; `None` where it has none.
fn unit<'a>(clause: Clause<'a>, words: &[&str]) -> Result<Option<f64>, WktError<'a>> {
    let Some(unit) = clause.find(words) else {
        return Ok(None);
    };
    unit.number(1)
        .filter(|size| *size > 0.0)
        .map(Some)
        .ok_or(WktError::Number(unit.word))
}

/// The unit the first of `clause`'s axes that has one states.
fn axis_unit<'a>(clause: Clause<'a>, words: &[&str]) -> Result<Option<f64>, WktError<'a>> {
    for axis in clause.clauses().filter(|part| part.is(&["AXIS"])) {
        if let Some(unit) = unit(axis, words)? {
            return Ok(Some(unit));
        }
    }
    Ok(None)
}

/// `count` of a unit, in radians: a quarter turn where rounding has carried it
/// past one, as a hundred grads are carried, since past it is no latitude.
fn radians(count: f64, unit: f64) -> f64 {
    let angle = count * unit;
    let past = abs(angle) - FRAC_PI_2;
    if past > 0.0 && past < 1e-14 {
        return if angle < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 };
    }
    angle
}

/// An angle's unit as it is, where a definition has it written short: a degree
/// a millionth out would put a meridian halfway round the earth twenty metres
/// off, and no unit in use is that near another.
fn exact(unit: f64) -> f64 {
    for known in [DEGREE, GRAD] {
        if abs(unit / known - 1.0) <= 1e-6 {
            return known;
        }
    }
    unit
}

/// Whether `name`'s letters and digits are `known`, which is in small letters.
fn same(name: &str, known: &str) -> bool {
    plain(name).eq(known.bytes())
}

/// Whether `name`'s letters and digits begin with `known`.
fn starts(name: &str, known: &str) -> bool {
    let mut letters = plain(name);
    known.bytes().all(|byte| letters.next() == Some(byte))
}

/// The letters and digits of a name, in small letters: an underscore, a blank
/// and a hyphen are one writer's and not the next's.
fn plain(name: &str) -> impl Iterator<Item = u8> + '_ {
    name.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|byte| byte.to_ascii_lowercase())
}

/// A number, as 18-010r7, 6.3.2 writes one.
fn number(word: &str) -> Option<f64> {
    let begins = |byte: &u8| byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.');
    word.as_bytes().first().filter(|byte| begins(byte))?;
    word.parse().ok().filter(|number: &f64| number.is_finite())
}

/// One item of a clause.
#[derive(Clone, Copy, Debug)]
enum Item<'a> {
    Clause(Clause<'a>),
    /// Between quotation marks, any doubled mark inside as it stands.
    Quoted(&'a str),
    /// A number, or a word of the definition's own.
    Word(&'a str),
}

/// A keyword and what its brackets hold.
#[derive(Clone, Copy, Debug)]
struct Clause<'a> {
    word: &'a str,
    inside: &'a str,
}

impl<'a> Clause<'a> {
    fn is(&self, words: &[&str]) -> bool {
        words
            .iter()
            .any(|word| self.word.eq_ignore_ascii_case(word))
    }

    fn items(&self) -> Items<'a> {
        Items(self.inside)
    }

    fn clauses(&self) -> impl Iterator<Item = Clause<'a>> {
        self.items().filter_map(|item| match item {
            Item::Clause(clause) => Some(clause),
            _ => None,
        })
    }

    /// The first clause directly inside this one that a word of `words` opens.
    fn find(&self, words: &[&str]) -> Option<Clause<'a>> {
        self.clauses().find(|clause| clause.is(words))
    }

    /// The name most clauses begin with.
    fn name(&self) -> Option<&'a str> {
        match self.items().next()? {
            Item::Quoted(name) => Some(name),
            _ => None,
        }
    }

    /// The number at `place` among the items.
    fn number(&self, place: usize) -> Option<f64> {
        match self.items().nth(place)? {
            Item::Word(word) => number(word),
            _ => None,
        }
    }

    /// The code the EPSG's list gives what this clause describes, where it
    /// states one: a number, or a quoted one as the older text has it.
    fn code(&self) -> Option<u32> {
        let id = self.clauses().find(|part| {
            part.is(&["ID", "AUTHORITY"]) && part.name().is_some_and(|name| same(name, "epsg"))
        })?;
        match id.items().nth(1)? {
            Item::Quoted(code) | Item::Word(code) => code.trim().parse().ok(),
            Item::Clause(_) => None,
        }
    }
}

/// The items of text [`whole`] has found whole.
#[derive(Clone, Copy, Debug)]
struct Items<'a>(&'a str);

impl<'a> Iterator for Items<'a> {
    type Item = Item<'a>;

    fn next(&mut self) -> Option<Item<'a>> {
        let rest = self.0.trim_start_matches(|c| blank(c) || c == ',');
        if rest.is_empty() {
            self.0 = rest;
            return None;
        }
        if let Some(quoted) = rest.strip_prefix('"') {
            let end = closing_mark(quoted.as_bytes())?;
            self.0 = &quoted[end + 1..];
            return Some(Item::Quoted(&quoted[..end]));
        }
        let end = rest.find(['[', '(', ',']).unwrap_or(rest.len());
        let word = rest[..end].trim_end_matches(blank);
        if rest[end..].starts_with(['[', '(']) {
            let inside = &rest[end + 1..];
            let close = closing_bracket(inside.as_bytes())?;
            self.0 = &inside[close + 1..];
            return Some(Item::Clause(Clause {
                word,
                inside: &inside[..close],
            }));
        }
        self.0 = &rest[end..];
        Some(Item::Word(word))
    }
}

fn blank(c: char) -> bool {
    c.is_ascii_whitespace()
}

/// Where the quotation mark that closes `text` is; two together are one of the
/// text's own.
fn closing_mark(text: &[u8]) -> Option<usize> {
    let mut at = 0;
    loop {
        at += text[at..].iter().position(|byte| *byte == b'"')?;
        if text.get(at + 1) != Some(&b'"') {
            return Some(at);
        }
        at += 2;
    }
}

/// Where the bracket that closes `text` is.
fn closing_bracket(text: &[u8]) -> Option<usize> {
    let mut open = 0usize;
    let mut at = 0;
    while let Some(byte) = text.get(at) {
        match byte {
            b'"' => at += closing_mark(&text[at + 1..])? + 1,
            b'[' | b'(' => open += 1,
            b']' | b')' if open == 0 => return Some(at),
            b']' | b')' => open -= 1,
            _ => {}
        }
        at += 1;
    }
    None
}

/// Whether `text` is one clause, whole, with nothing after it; the first byte
/// that keeps it from being so, else.
fn whole(text: &str) -> Result<(), usize> {
    /// What has been read of an item.
    #[derive(Clone, Copy, PartialEq)]
    enum Read {
        Nothing,
        /// Letters or digits, which more may follow.
        Letters,
        /// A word a blank has ended, which a bracket may still follow.
        Word,
        /// All of it.
        All,
    }
    let bytes = text.as_bytes();
    let mut closers = [0u8; DEEPEST];
    let mut depth = 0;
    let mut read = Read::Nothing;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' if read == Read::Nothing && depth > 0 => {
                at += closing_mark(&bytes[at + 1..]).ok_or(at)? + 1;
                read = Read::All;
            }
            b'[' | b'(' if matches!(read, Read::Letters | Read::Word) => {
                *closers.get_mut(depth).ok_or(at)? = if *byte == b'[' { b']' } else { b')' };
                depth += 1;
                read = Read::Nothing;
            }
            b']' | b')' if read != Read::Nothing && depth > 0 && closers[depth - 1] == *byte => {
                depth -= 1;
                read = Read::All;
            }
            b',' if read != Read::Nothing && depth > 0 => read = Read::Nothing,
            byte if byte.is_ascii_whitespace() => {
                if read == Read::Letters {
                    read = Read::Word;
                }
            }
            b'"' | b'[' | b'(' | b']' | b')' | b',' => return Err(at),
            _ if matches!(read, Read::Nothing | Read::Letters) => read = Read::Letters,
            _ => return Err(at),
        }
        at += 1;
    }
    if depth == 0 && read == Read::All {
        Ok(())
    } else {
        Err(bytes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    fn angle(degrees: f64, minutes: f64, seconds: f64) -> f64 {
        (degrees + minutes / 60.0 + seconds / 3600.0).to_radians()
    }

    #[track_caller]
    fn read(text: &str) -> System {
        System::parse(text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }

    #[track_caller]
    fn method(system: &System) -> Method {
        system.projection().expect("a map").method()
    }

    #[track_caller]
    fn near(found: [f64; 2], stated: [f64; 2], by: f64) {
        for (at, stated) in found.iter().zip(stated) {
            assert!((at - stated).abs() <= by, "{found:?}; stated {stated:?}");
        }
    }

    /// OGC 01-009, 7.4: the older text's own example.
    const NATIONAL_GRID: &str = r#"
       COMPD_CS[
           "OSGB36 / British National Grid + ODN",
           PROJCS[
               "OSGB 1936 / British National Grid",
               GEOGCS[
                    "OSGB 1936",
                    DATUM[
                        "OSGB_1936",
                        SPHEROID[
                            "Airy 1830",6377563.396,299.3249646,
                            AUTHORITY["EPSG","7001"]
                        ],
                        TOWGS84[375,-111,431,0,0,0,0],
                        AUTHORITY["EPSG","6277"]
                    ],
                    PRIMEM[
                        "Greenwich",0,
                        AUTHORITY["EPSG","8901"]
                    ],
                    UNIT[
                        "DMSH",
                        0.0174532925199433,
                        AUTHORITY["EPSG","9108"]
                    ],
                    AXIS["Lat",NORTH],
                    AXIS["Long",EAST],
                    AUTHORITY["EPSG","4277"]
               ],
               PROJECTION["Transverse_Mercator"],
               PARAMETER["latitude_of_origin",49],
               PARAMETER["central_meridian",-2],
               PARAMETER["scale_factor",0.999601272],
               PARAMETER["false_easting",400000],
               PARAMETER["false_northing",-100000],
               UNIT[
                    "metre",1,
                    AUTHORITY["EPSG","9001"]
               ],
               AXIS["E",EAST],
               AXIS["N",NORTH],
               AUTHORITY["EPSG","27700"]
           ],
           VERT_CS[
               "Newlyn",
               VERT_DATUM[
                    "Ordnance Datum Newlyn",2005,
                    AUTHORITY["EPSG","5101"]
               ],
               UNIT[
                    "metre",1,
                    AUTHORITY["EPSG","9001"]
               ],
               AXIS["Up",UP],
               AUTHORITY["EPSG","5701"]
           ],
           AUTHORITY["EPSG","7405"]
       ]
"#;

    #[test]
    fn the_older_texts_published_example_parses_to_its_numbers() {
        let grid = read(NATIONAL_GRID);
        let datum = grid.datum();
        let airy = Ellipsoid::new(6_377_563.396, 299.324_964_6).unwrap();
        assert_eq!(*datum.ellipsoid(), airy);
        assert_eq!(datum.prime_meridian(), 0.0);
        assert_eq!(
            datum.transformation(),
            Some(&SevenParameters {
                shift: [375.0, -111.0, 431.0],
                ..SevenParameters::default()
            })
        );
        assert_eq!(grid.unit(), 1.0);
        assert_eq!(
            method(&grid),
            Method::TransverseMercator {
                latitude: 49f64.to_radians(),
                longitude: -2f64.to_radians(),
                scale: 0.999_601_272,
                south: false,
            }
        );

        // Ordnance Survey, *A Guide to Coordinate Systems in Great Britain*,
        // annex C: the point it works through on this grid.
        let place = [angle(52.0, 39.0, 27.2531), angle(1.0, 43.0, 4.5177)];
        let published = [651_409.903, 313_177.270];
        near(grid.coordinates(place).unwrap(), published, 0.0015);
        near(grid.place(published).unwrap(), place, 3e-10);
        // A vertical system first is stepped over all the same.
        let other = "COMPD_CS[\"x\",VERT_CS[\"y\"],";
        let turned = NATIONAL_GRID.replacen("COMPD_CS[", other, 1);
        assert_eq!(read(&turned), grid);
    }

    /// OGC 18-010r7, 9.5, examples 1, 2, 3 (its remarks in parentheses, which
    /// it says are not part of the text, left out) and 4.
    const NEWER_MAPS: [&str; 4] = [
        r#"PROJCRS["ETRS89 Lambert Azimuthal Equal Area CRS",  BASEGEOGCRS["ETRS89",
     DATUM["ETRS89",
       ELLIPSOID["GRS 80",6378137,298.257222101,LENGTHUNIT["metre",1.0]]
     ],ID["EuroGeographics","ETRS89-LatLon"]
   ],
   CONVERSION["LAEA",
     METHOD["Lambert Azimuthal Equal Area",ID["EPSG",9820]],
     PARAMETER["Latitude of origin",52.0,
       ANGLEUNIT["degree",0.0174532925199433]],
     PARAMETER["Longitude of origin",10.0,
      ANGLEUNIT["degree",0.0174532925199433]],
     PARAMETER["False easting",4321000.0,LENGTHUNIT["metre",1.0]],
     PARAMETER["False northing",3210000.0,LENGTHUNIT["metre",1.0]]
   ],
   CS[Cartesian,2],
     AXIS["(Y)",north,ORDER[1]],
     AXIS["(X)",east,ORDER[2]],
     LENGTHUNIT["metre",1.0],
   USAGE[SCOPE["Description of a purpose"],AREA["An area description"]],
   ID["EuroGeographics","ETRS-LAEA"]
   ]"#,
        r#"PROJCRS["NAD27 / Texas South Central",
   BASEGEOGCRS["NAD27",
     DATUM["North American Datum 1927",
       ELLIPSOID["Clarke 1866",20925832.164,294.97869821,
         LENGTHUNIT["US survey foot",0.304800609601219]]
                ]
              ],
   CONVERSION["Texas South Central SPCS27",
     METHOD["Lambert Conic Conformal (2SP)",ID["EPSG",9802]],
     PARAMETER["Latitude of false origin",27.83333333333333,
      ANGLEUNIT["degree",0.0174532925199433],ID["EPSG",8821]],
     PARAMETER["Longitude of false origin",-99.0,
       ANGLEUNIT["degree",0.0174532925199433],ID["EPSG",8822]],
     PARAMETER["Latitude of 1st standard parallel",28.383333333333,
      ANGLEUNIT["degree",0.0174532925199433],ID["EPSG",8823]],
     PARAMETER["Latitude of 2nd standard parallel",30.283333333333,
      ANGLEUNIT["degree",0.0174532925199433],ID["EPSG",8824]],
     PARAMETER["Easting at false origin",2000000.0,
       LENGTHUNIT["US survey foot",0.304800609601219],ID["EPSG",8826]],
     PARAMETER["Northing at false origin",0.0,
       LENGTHUNIT["US survey foot",0.304800609601219],ID["EPSG",8827]]
              ],
   CS[Cartesian,2],
     AXIS["(X)",east],
     AXIS["(Y)",north],
     LENGTHUNIT["US survey foot",0.304800609601219],
   REMARK["Fundamental point: Meade's Ranch KS, latitude 39°13'26.686""N,
   longitude 98°32'30.506""W."]
            ]"#,
        r#"PROJCRS["NAD83 UTM 10",
  BASEGEOGCRS["NAD83(86)",
    DATUM["North American Datum 1983",
      ELLIPSOID["GRS 1980",6378137,298.257222101]],
    PRIMEM["Greenwich",0]],
  CONVERSION["UTM zone 10N",
    METHOD["Transverse Mercator"],
    PARAMETER["Latitude of natural origin",0.0],
    PARAMETER["Longitude of natural origin",-123.0],
    PARAMETER["Scale factor",0.9996],
    PARAMETER["False easting",500000.0],
    PARAMETER["False northing",0.0],
    ID["EPSG",16010]],
  CS[Cartesian,2],
    AXIS["(E)",east,ORDER[1]],
    AXIS["(N)",north,ORDER[2]],
    LENGTHUNIT["metre",1.0],
  REMARK["In this example parameter value units are not given. This is allowed for backward compatibility. However it is strongly recommended that units are explicitly given in the string, as in the previous two examples."]]"#,
        r#"PROJCRS["WGS 84 (G1762) / UTM zone 31N 3D",  BASEGEOGCRS["WGS 84",
     DATUM["World Geodetic System of 1984 (G1762)",
       ELLIPSOID["WGS 84",6378137, 298.257223563,LENGTHUNIT["metre",1.0]]
                ]
              ],
   CONVERSION["UTM zone 31N 3D",
     METHOD["Transverse Mercator (3D)"],
     PARAMETER["Latitude of origin",0.0,
       ANGLEUNIT["degree",0.0174532925199433]],
     PARAMETER["Longitude of origin",3.0,
      ANGLEUNIT["degree",0.0174532925199433]],
                PARAMETER["Scale factor",0.9996,SCALEUNIT["unity",1.0]],
     PARAMETER["False easting",500000.0,LENGTHUNIT["metre",1.0]],
     PARAMETER["False northing",0.0,LENGTHUNIT["metre",1.0]]
              ],
   CS[Cartesian,3],
     AXIS["(E)",east,ORDER[1]],
     AXIS["(N)",north,ORDER[2]],
                AXIS["ellipsoidal height (h)",up,ORDER[3]],
     LENGTHUNIT["metre",1.0]
            ]"#,
    ];

    #[test]
    fn the_newer_texts_published_maps_parse_to_their_numbers() {
        let [europe, texas, west, height] = NEWER_MAPS.map(read);
        assert_eq!(
            method(&europe),
            Method::LambertAzimuthalEqualArea {
                latitude: 52f64.to_radians(),
                longitude: 10f64.to_radians(),
            }
        );
        let origin = [52f64.to_radians(), 10f64.to_radians()];
        near(
            europe.coordinates(origin).unwrap(),
            [4_321_000.0, 3_210_000.0],
            1e-6,
        );
        assert_eq!(europe.datum().transformation(), None);

        // The ellipsoid in its own unit, and the coordinates in the map's.
        let foot = 0.304_800_609_601_219;
        let clarke = texas.datum().ellipsoid();
        assert!((clarke.semi_major() - 6_378_206.4).abs() < 1e-3);
        assert_eq!(texas.unit(), foot);
        let degrees = |degrees: f64| degrees.to_radians();
        assert_eq!(
            method(&texas),
            Method::LambertConformalConic {
                latitude: degrees(27.833_333_333_333_33),
                longitude: degrees(-99.0),
                parallels: [degrees(28.383_333_333_333), degrees(30.283_333_333_333)],
                scale: 1.0,
            }
        );
        let origin = [degrees(27.833_333_333_333_33), degrees(-99.0)];
        near(texas.coordinates(origin).unwrap(), [2e6, 0.0], 1e-6);
        near(texas.place([2e6, 0.0]).unwrap(), origin, 1e-14);

        for (map, meridian) in [(west, -123.0), (height, 3.0)] {
            let made = Method::TransverseMercator {
                latitude: 0.0,
                longitude: f64::to_radians(meridian),
                scale: 0.9996,
                south: false,
            };
            assert_eq!(method(&map), made);
            let ellipsoid = *map.datum().ellipsoid();
            let shift = [500_000.0, 0.0];
            assert_eq!(
                map.projection(),
                Projection::new(ellipsoid, made, shift).as_ref()
            );
        }
        // North America's datum is not said to be WGS 84, and WGS 84 is.
        assert_eq!(west.datum().transformation(), None);
        let still = SevenParameters::default();
        assert_eq!(height.datum().transformation(), Some(&still));
        assert_eq!(*height.datum().ellipsoid(), Ellipsoid::WGS84);
    }

    /// OGC 18-010r7, 8.4, examples 1 to 4.
    const NEWER_GLOBES: [&str; 4] = [
        r#"GEODCRS["JGD2000",
  DATUM["Japanese Geodetic Datum 2000",
    ELLIPSOID["GRS 1980",6378137,298.257222101]
  ],
  CS[Cartesian,3],
    AXIS["(X)",geocentricX],
    AXIS["(Y)",geocentricY],
    AXIS["(Z)",geocentricZ],
    LENGTHUNIT["metre",1.0],
  USAGE[SCOPE["Geodesy, topographic mapping and cadastre"],
    AREA["Japan"],
    BBOX[17.09,122.38,46.05,157.64],
    TIMEEXTENT[2002-04-01,2011-10-21]
  ],
  ID["EPSG",4946,URI["urn:ogc:def:crs:EPSG::4946"]],
  REMARK["注：JGD2000ジオセントリックは現在JGD2011に代わりました。"]
]"#,
        r#"GEOGCRS["WGS 84 (G1762)",
  DYNAMIC[FRAMEEPOCH[2005.0]],
  TRF["World Geodetic System 1984 (G1762)",
    ELLIPSOID["WGS 84",6378137,298.257223563,LENGTHUNIT["metre",1.0]
    ]
  ],
  CS[ellipsoidal,3],
    AXIS["(lat)",north,ANGLEUNIT["degree",0.0174532925199433]],
    AXIS["(lon)",east,ANGLEUNIT["degree",0.0174532925199433]],
    AXIS["ellipsoidal height (h)",up,LENGTHUNIT["metre",1.0]]
]"#,
        r#"GEOGRAPHICCRS["NAD83",
  DATUM["North American Datum 1983",
    ELLIPSOID["GRS 1980",6378137,298.257222101,LENGTHUNIT["metre",1.0]]
  ],
  CS[ellipsoidal,2],
    AXIS["latitude",north],
    AXIS["longitude",east],
    ANGLEUNIT["degree",0.017453292519943],
  ID["EPSG",4269],
  REMARK["1986 realisation"]
]"#,
        r#"GEOGCRS["NTF (Paris)",
  DATUM["Nouvelle Triangulation Francaise",
    ELLIPSOID["Clarke 1880 (IGN)",6378249.2,293.4660213]
  ],
  PRIMEM["Paris",2.5969213],
  CS[ellipsoidal,2],
    AXIS["latitude",north,ORDER[1]],
    AXIS["longitude",east,ORDER[2]],
    ANGLEUNIT["grad",0.015707963267949],
  REMARK["Nouvelle Triangulation Française"]
]"#,
    ];

    #[test]
    fn the_newer_texts_published_globes_parse_to_their_numbers() {
        let [centre, dynamic, north, paris] = NEWER_GLOBES;
        assert_eq!(System::parse(centre), Err(WktError::Kind("GEODCRS")));

        for (text, wgs84) in [(dynamic, true), (north, false)] {
            let globe = read(text);
            assert_eq!(globe.projection(), None);
            assert_eq!(globe.unit(), DEGREE);
            assert_eq!(globe.datum().transformation().is_some(), wgs84);
            // The longitude first, whatever comes first in the text.
            let place = globe.place([-122.5, 45.25]).unwrap();
            near(
                place,
                [45.25f64.to_radians(), -122.5f64.to_radians()],
                1e-15,
            );
            near(globe.coordinates(place).unwrap(), [-122.5, 45.25], 1e-13);
            assert_eq!(globe.place([0.0, 90.5]), None);
            assert_eq!(globe.place([f64::NAN, 0.0]), None);
        }

        let paris = read(paris);
        assert_eq!(paris.unit(), std::f64::consts::PI / 200.0);
        // 18-010r7, 8.2.2 d): in the system's grads. Paris is 2°20'14.025"
        // east of Greenwich.
        let east = angle(2.0, 20.0, 14.025);
        assert!((paris.datum().prime_meridian() - east).abs() < 1e-10);
        // A hundred grads are a pole, to the last bit.
        for (grads, pole) in [(100.0, FRAC_PI_2), (-100.0, -FRAC_PI_2)] {
            let [latitude, longitude] = paris.place([50.0, grads]).unwrap();
            assert_eq!(latitude, pole);
            assert!((longitude - std::f64::consts::FRAC_PI_4).abs() < 1e-15);
        }
        assert_eq!(paris.place([50.0, 100.000_001]), None);
    }

    /// OGC 18-010r7, 7.6: a datum of several realisations.
    #[test]
    fn a_datum_of_several_realisations_is_read() {
        let members = r#"ENSEMBLE["WGS 84 ensemble",
                 MEMBER["WGS 84 (TRANSIT)",ID["EPSG",1166]],
                 MEMBER["WGS 84 (G730)",ID["EPSG",1152]],
                 MEMBER["WGS 84 (G834)",ID["EPSG",1153]],
                 MEMBER["WGS 84 (G1150)",ID["EPSG",1154]],
                 MEMBER["WGS 84 (G1674)",ID["EPSG",1155]],
                 MEMBER["WGS 84 (G1762)",ID["EPSG",1156]],
                 ELLIPSOID["WGS 84",6378137,298.2572236,LENGTHUNIT["metre",1.0]],
                 ENSEMBLEACCURACY[2]
              ]"#;
        let globe = read(&format!("GEOGCRS[\"WGS 84\",{members},CS[ellipsoidal,2]]"));
        let whole = Ellipsoid::new(6_378_137.0, 298.257_223_6).unwrap();
        assert_eq!(*globe.datum().ellipsoid(), whole);
        assert!(globe.datum().transformation().is_some());
        assert_eq!(globe.unit(), DEGREE);
    }

    /// `source`, bound to WGS 84 by `stated`.
    fn bound(stated: &str) -> String {
        let globe = |name: &str, ellipsoid: &str| {
            format!(
                "GEOGCRS[\"g\",DATUM[\"{name}\",ELLIPSOID[\"e\",{ellipsoid}]],\
                 CS[ellipsoidal,2],ANGLEUNIT[\"degree\",0.0174532925199433]]"
            )
        };
        let source = globe("Amersfoort", "6377397.155,299.1528128");
        let target = globe("World Geodetic System 1984", "6378137,298.257223563");
        format!("BOUNDCRS[SOURCECRS[{source}],TARGETCRS[{target}],{stated}]")
    }

    /// OGC 18-010r7, 20.3 and 20.2.3: what the examples state, from the system
    /// to WGS 84.
    #[test]
    fn a_bound_systems_transformation_is_its_datums() {
        // Example 3: a coordinate frame, whose angles turn the axes.
        let frame = read(&bound(
            r#"ABRIDGEDTRANSFORMATION["Amersfoort to ETRS89 (3)",
    METHOD["Coordinate Frame",ID["EPSG",1032]],
    PARAMETER["X-axis translation",565.2369,ID["EPSG",8605]],
    PARAMETER["Y-axis translation",50.0087,ID["EPSG",8606]],
    PARAMETER["Z-axis translation",465.658,ID["EPSG",8607]],
    PARAMETER["X-axis rotation",0.407,ID["EPSG",8608]],
    PARAMETER["Y-axis rotation",-0.351,ID["EPSG",8609]],
    PARAMETER["Z-axis rotation",1.870,ID["EPSG",8610]],
    PARAMETER["Scale difference",1.000004812,ID["EPSG",8611]]]"#,
        ));
        let moved = *frame.datum().transformation().expect("it states one");
        assert_eq!(moved.shift, [565.2369, 50.0087, 465.658]);
        for (turn, seconds) in moved.turn.iter().zip([-0.407, 0.351, -1.870]) {
            // 20.2.3 b): a second is 4.848136811095E-06 radian.
            assert!((turn - seconds * 4.848_136_811_095e-6).abs() < 1e-17);
        }
        assert!((moved.growth - 4.812e-6).abs() < 1e-15);

        // The same turns as a position vector's are the older text's, by the
        // code where the name is unknown.
        let turned = bound(
            r#"ABRIDGEDTRANSFORMATION["a",METHOD["Burša",ID["EPSG",9606]],
    PARAMETER["dX",565.2369],PARAMETER["dY",50.0087],PARAMETER["dZ",465.658],
    PARAMETER["rX",-0.407],PARAMETER["rY",0.351],PARAMETER["rZ",-1.870],
    PARAMETER["dS",1.000004812]]"#,
        );
        assert_eq!(read(&turned).datum().transformation(), Some(&moved));

        // 20.2.3's own example, three of the seven.
        let three = read(&bound(
            r#"ABRIDGEDTRANSFORMATION["Tokyo to JGD2000 (GSI)",
                METHOD["Geocentric translations",ID["EPSG",1031]],
                PARAMETER["X-axis translation",-146.414],
                PARAMETER["Y-axis translation",507.337],
                PARAMETER["Z-axis translation",680.507]
              ]"#,
        ));
        let shift = SevenParameters {
            shift: [-146.414, 507.337, 680.507],
            ..SevenParameters::default()
        };
        assert_eq!(three.datum().transformation(), Some(&shift));

        // Example 1, whole: by files of differences, to a datum that is not
        // WGS 84. The system is understood all the same.
        let grid = read(
            r#"BOUNDCRS[
  SOURCECRS[
    GEODCRS["NAD27",
      DATUM["North American Datum 1927",
        ELLIPSOID["Clarke 1866",6378206.4,294.978698213]
      ],
      CS[ellipsoidal,2],
      AXIS["latitude",north],AXIS["longitude",east],
      ANGLEUNIT["degree",0.0174532925199433]
    ]
  ],
  TARGETCRS[
    GEODCRS["NAD83",
      DATUM["North American Datum 1983",
        ELLIPSOID["GRS 1980",6378137,298.2572221]
      ],
      CS[ellipsoidal,2],
      AXIS["latitude",north],AXIS["longitude",east],
      ANGLEUNIT["degree",0.0174532925199433]
    ]
  ],
  ABRIDGEDTRANSFORMATION["NAD27 to NAD83 Alaska",
    METHOD["NADCON",ID["EPSG",9613]],
    PARAMETERFILE["Latitude difference file","alaska.las"],
    PARAMETERFILE["Longitude difference file","alaska.los"]]
]"#,
        );
        assert_eq!(grid.datum().transformation(), None);
        assert_eq!(grid.datum().ellipsoid().semi_major(), 6_378_206.4);

        for (wrong, error) in [
            (
                r#"ABRIDGEDTRANSFORMATION["a",METHOD["Position Vector"],PARAMETER["dX",1]]"#,
                WktError::Unstated("X-axis, Y-axis and Z-axis translation"),
            ),
            (
                r#"ABRIDGEDTRANSFORMATION["a",METHOD["Position Vector"],PARAMETER["dW",1]]"#,
                WktError::Parameter("dW"),
            ),
            (
                r#"ABRIDGEDTRANSFORMATION["a",METHOD["Position Vector"],
                   PARAMETER["dX",1],PARAMETER["dY",1],PARAMETER["dZ",1],PARAMETER["dS",4.8]]"#,
                WktError::Number("ABRIDGEDTRANSFORMATION"),
            ),
        ] {
            assert_eq!(System::parse(&bound(wrong)), Err(error), "{wrong}");
        }
    }

    /// OGC 01-009, 7.3.18: three, six or seven, and the seven are a position
    /// vector's, in seconds of arc and parts in a million.
    #[test]
    fn a_datums_parameters_are_three_six_or_seven() {
        let grid = |numbers: &str| NATIONAL_GRID.replace("375,-111,431,0,0,0,0", numbers);
        let of = |numbers: &str| *read(&grid(numbers)).datum().transformation().unwrap();
        let three = of("375,-111,431");
        assert_eq!(three.shift, [375.0, -111.0, 431.0]);
        assert_eq!((three.turn, three.growth), ([0.0; 3], 0.0));
        let six = of("446.448,-125.157,542.06,0.15,0.247,0.842");
        assert!((six.turn[2] - 0.842 * 4.848_136_811_095e-6).abs() < 1e-17);
        assert_eq!(of("1,2,3,0,0,0,-20.489").growth, -20.489 * 1e-6);
        for numbers in [
            "375",
            "1,2,3,4",
            "1,2,3,4,5,6,7,8",
            "1,2,x",
            "1,2,3,0,0,0,4e4",
        ] {
            let text = grid(numbers);
            assert_eq!(System::parse(&text), Err(WktError::Number("TOWGS84")));
        }

        // Out and back, longitudes from the datum's own meridian on one side
        // and from Greenwich on the other.
        let text = grid("446.448,-125.157,542.06,0.15,0.247,0.842,-20.489")
            .replace("\"Greenwich\",0", "\"Paris\",2.33722917");
        let grid = read(&text);
        let there = Position {
            latitude: 0.9,
            longitude: 0.02,
            height: 12.0,
        };
        let global = grid.datum().to_wgs84(there).unwrap();
        let from_greenwich = 0.02 + 2.337_229_17f64.to_radians();
        assert!((global.longitude - from_greenwich).abs() < 1e-4);
        let back = grid.datum().from_wgs84(global).unwrap();
        near(
            [back.latitude, back.longitude],
            [there.latitude, there.longitude],
            1e-14,
        );
        assert!((back.height - 12.0).abs() < 1e-7);
        assert_eq!(read(NEWER_MAPS[0]).datum().to_wgs84(there), None);
    }

    /// `PROJCS` text of a projection by its parameters, in degrees and metres.
    fn older(name: &str, parameters: &[(&str, &str)]) -> String {
        let parameters: Vec<String> = parameters
            .iter()
            .map(|(name, value)| format!("PARAMETER[\"{name}\",{value}],"))
            .collect();
        format!(
            "PROJCS[\"p\",GEOGCS[\"g\",DATUM[\"d\",SPHEROID[\"s\",6378137,298.257222101]],\
             PRIMEM[\"Greenwich\",0],UNIT[\"degree\",0.0174532925199433]],\
             PROJECTION[\"{name}\"],{}UNIT[\"metre\",1]]",
            parameters.concat()
        )
    }

    /// Every projection by every name it has, each parameter it needs missed
    /// where it is left out, and one it has no use for refused.
    #[test]
    fn every_projection_is_known_by_its_names_and_needs_its_parameters() {
        const TWO: &[(&str, &str)] = &[("Latitude_Of_Origin", "40"), ("Central_Meridian", "-96")];
        const CONIC: &[(&str, &str)] = &[
            ("latitude_of_center", "23"),
            ("longitude_of_center", "-96"),
            ("standard_parallel_1", "29.5"),
            ("standard_parallel_2", "45.5"),
        ];
        const SKEW: &[(&str, &str)] = &[
            ("latitude_of_center", "45"),
            ("longitude_of_center", "-86"),
            ("azimuth", "337.25"),
        ];
        const PARALLEL: &[(&str, &str)] =
            &[("standard_parallel_1", "30"), ("central_meridian", "-96")];
        const POINTS: &[(&str, &str)] = &[
            ("latitude_of_origin", "40"),
            ("latitude_of_point_1", "47.5"),
            ("longitude_of_point_1", "-122.3"),
            ("latitude_of_point_2", "25.7"),
            ("longitude_of_point_2", "-80.2"),
        ];
        const MERIDIAN: &[(&str, &str)] = &[("central_meridian", "-96")];
        for (kind, names, codes) in KNOWN {
            // Southern Africa's grows west and south; the rest east and north.
            let (parameters, place): (&[(&str, &str)], [f64; 2]) = match kind {
                Kind::Albers | Kind::EquidistantConic | Kind::LambertOnTwo => {
                    (CONIC, [35.0, -90.0])
                }
                Kind::ObliqueFromEquator | Kind::ObliqueFromCentre => (SKEW, [44.0, -85.0]),
                Kind::ObliqueThroughPoints => (POINTS, [41.0, -100.0]),
                Kind::CylindricalEqualArea => (PARALLEL, [35.0, -90.0]),
                Kind::Mercator | Kind::MercatorOnSphere | Kind::Sinusoidal => {
                    (MERIDIAN, [35.0, -90.0])
                }
                Kind::NorthPole => (
                    &[("standard_parallel_1", "70"), ("central_meridian", "-45")],
                    [80.0, 10.0],
                ),
                Kind::SouthPole => (
                    &[("standard_parallel_1", "-71"), ("central_meridian", "0")],
                    [-80.0, 10.0],
                ),
                Kind::PolarStereographic => (
                    &[("latitude_of_origin", "90"), ("central_meridian", "-45")],
                    [80.0, 10.0],
                ),
                _ => (TWO, [41.0, -95.0]),
            };
            for name in *names {
                let map = read(&older(name, parameters));
                let place = place.map(f64::to_radians);
                let coordinates = map.coordinates(place).expect("on the map");
                near(map.place(coordinates).unwrap(), place, 1e-11);

                for left in 0..parameters.len() {
                    let mut fewer = parameters.to_vec();
                    fewer.remove(left);
                    let text = older(name, &fewer);
                    assert!(
                        matches!(System::parse(&text), Err(WktError::Unstated(_))),
                        "{name} without {}",
                        parameters[left].0
                    );
                }
                let mut more = parameters.to_vec();
                more.push(("satellite_height", "35785831"));
                let text = older(name, &more);
                let refused = Err(WktError::Parameter("satellite_height"));
                assert_eq!(System::parse(&text), refused, "{name}");
                more.pop();
                more.push(("satellite_height", "0"));
                assert_eq!(read(&older(name, &more)), map, "{name}");
            }
            // By the code alone, in either text's spelling of one.
            for code in *codes {
                for id in [
                    format!("ID[\"EPSG\",{code}]"),
                    format!("AUTHORITY[\"EPSG\",\"{code}\"]"),
                ] {
                    let known_by = |name: &str| older(name, parameters);
                    let text = known_by("no name").replace(
                        "PROJECTION[\"no name\"]",
                        &format!("PROJECTION[\"no name\",{id}]"),
                    );
                    assert_eq!(read(&text), read(&known_by(names[0])), "{code}");
                }
            }
        }
    }

    #[test]
    fn each_name_makes_its_own_map() {
        let degrees = |degrees: f64| degrees.to_radians();
        let of = |name: &str, parameters: &[(&str, &str)]| method(&read(&older(name, parameters)));
        let refused = |name: &str, parameters: &[(&str, &str)]| {
            matches!(
                System::parse(&older(name, parameters)),
                Err(WktError::Parameter(_))
            )
        };
        let centre = ("central_meridian", "-45");

        // A pole's map: at the pole, on a parallel, and on a parallel given as
        // the origin.
        let polar = |parallel: f64, scale: f64| Method::PolarStereographic {
            parallel: degrees(parallel),
            longitude: degrees(-45.0),
            scale,
        };
        let pole = ("latitude_of_origin", "90");
        for (parameters, made) in [
            (
                vec![pole, centre, ("scale_factor", "0.994")],
                polar(90.0, 0.994),
            ),
            (
                vec![("latitude_of_origin", "-71"), centre],
                polar(-71.0, 1.0),
            ),
            (
                vec![pole, centre, ("standard_parallel_1", "70")],
                polar(70.0, 1.0),
            ),
            (vec![centre, ("standard_parallel", "70")], polar(70.0, 1.0)),
        ] {
            assert_eq!(of("Polar_Stereographic", &parameters), made);
        }
        let across = ("standard_parallel_1", "-70");
        assert!(refused("Polar_Stereographic", &[pole, centre, across]));
        assert!(refused("Stereographic_North_Pole", &[centre, across]));

        // Lambert's on one parallel, stated once or twice over, and on two.
        let lambert = |parallels: [f64; 2], scale: f64| Method::LambertConformalConic {
            latitude: degrees(46.8),
            longitude: degrees(-45.0),
            parallels: parallels.map(degrees),
            scale,
        };
        let origin = ("latitude_of_origin", "46.8");
        let one = ("standard_parallel_1", "46.8");
        let scale = ("scale_factor", "0.99987742");
        for (parameters, made) in [
            (
                vec![origin, centre, scale],
                lambert([46.8; 2], 0.999_877_42),
            ),
            (
                vec![origin, centre, one, scale],
                lambert([46.8; 2], 0.999_877_42),
            ),
            (vec![centre, one], lambert([46.8; 2], 1.0)),
            (
                vec![origin, centre, one, ("standard_parallel_2", "44")],
                lambert([46.8, 44.0], 1.0),
            ),
        ] {
            assert_eq!(of("Lambert_Conformal_Conic", &parameters), made);
        }

        // The Mercator by its scale and by its parallel, never both.
        let shrunk = ("scale_factor", "0.997");
        assert_eq!(
            of("Mercator_1SP", &[centre, shrunk]),
            Method::Mercator {
                latitude: 0.0,
                longitude: degrees(-45.0),
                scale: 0.997
            }
        );
        assert_eq!(
            of("Mercator_2SP", &[centre, ("standard_parallel_1", "42")]),
            Method::MercatorAtParallel {
                latitude: 0.0,
                longitude: degrees(-45.0),
                parallel: degrees(42.0)
            }
        );
        assert!(refused(
            "Mercator",
            &[centre, shrunk, ("standard_parallel_1", "42")]
        ));

        // The web's, by its name and by the older text's way of saying it.
        let sphere = Method::MercatorOnSphere { longitude: 0.0 };
        let web = older(
            "Mercator_1SP",
            &[("central_meridian", "0"), ("scale_factor", "1")],
        )
        .replace(
            "UNIT[\"metre\",1]]",
            "UNIT[\"metre\",1],EXTENSION[\"PROJ4\",\"+proj=merc +nadgrids=@null\"]]",
        );
        assert_eq!(method(&read(&web)), sphere);
        assert_eq!(
            of(
                "Mercator_Auxiliary_Sphere",
                &[
                    ("Central_Meridian", "0.0"),
                    ("Standard_Parallel_1", "0.0"),
                    ("Auxiliary_Sphere_Type", "0.0")
                ]
            ),
            sphere
        );
        assert!(refused(
            "Mercator_Auxiliary_Sphere",
            &[("Central_Meridian", "0"), ("Auxiliary_Sphere_Type", "3")]
        ));

        // The skew grid turned back by the azimuth where nothing else is said.
        let skew = [
            ("latitude_of_center", "4"),
            ("longitude_of_center", "115"),
            ("azimuth", "53.5"),
        ];
        let turned = [&skew[..], &[("rectified_grid_angle", "53.25")]].concat();
        for (name, parameters, angle, centred) in [
            ("Hotine_Oblique_Mercator", &skew[..], 53.5, false),
            ("Oblique_Mercator", &turned[..], 53.25, true),
        ] {
            let Method::ObliqueMercator {
                rectified,
                centred: from,
                ..
            } = of(name, parameters)
            else {
                panic!("{name}");
            };
            assert_eq!((rectified, from), (degrees(angle), centred));
        }
    }

    /// Southern Africa's coordinates grow west and south: by the method's
    /// name, by a scale of minus one, and by an ordinary map's axes.
    #[test]
    fn a_map_orientated_south_is_one_map_however_it_is_said() {
        let lo = [("latitude_of_origin", "0"), ("central_meridian", "29")];
        let south = read(&older("Transverse_Mercator_South_Orientated", &lo));
        let place = [f64::to_radians(-25.73), f64::to_radians(28.28)];
        let [west, down] = south.coordinates(place).unwrap();
        assert!(west > 72_000.0 && down > 2_846_000.0, "{west} {down}");

        let turned = [&lo[..], &[("scale_factor", "-1")]].concat();
        let by_scale = read(&older("Transverse_Mercator", &turned));
        assert_eq!(by_scale.coordinates(place), Some([west, down]));

        let axes = |text: &str, axes: &str| text.replace("UNIT[\"metre\",1]]", axes);
        let ways = "UNIT[\"metre\",1],AXIS[\"Y\",WEST],AXIS[\"X\",SOUTH]]";
        for name in [
            "Transverse_Mercator",
            "Transverse_Mercator_South_Orientated",
        ] {
            let map = read(&axes(&older(name, &lo), ways));
            assert_eq!(map.coordinates(place), Some([west, down]), "{name}");
            near(map.place([west, down]).unwrap(), place, 1e-14);
        }

        // A polar map's axes both run along meridians, and turn nothing.
        let polar = older(
            "Polar_Stereographic",
            &[("latitude_of_origin", "70"), ("central_meridian", "-45")],
        );
        let ways = "UNIT[\"metre\",1],AXIS[\"X\",SOUTH],AXIS[\"Y\",SOUTH]]";
        assert_eq!(read(&axes(&polar, ways)), read(&polar));
    }

    /// The older text's parameters are in the system's own units, and the
    /// newer's in degrees and metres where they name none.
    #[test]
    fn parameters_are_in_the_units_each_text_says() {
        let text = older(
            "Lambert_Conformal_Conic_1SP",
            &[
                ("latitude_of_origin", "52"),
                ("central_meridian", "0"),
                ("scale_factor", "0.99987742"),
                ("false_easting", "600"),
                ("false_northing", "2200"),
            ],
        )
        .replace(
            "\"degree\",0.0174532925199433",
            "\"grad\",0.01570796326794897",
        )
        .replace("\"metre\",1", "\"kilometre\",1000")
        .replace("\"Greenwich\",0", "\"Paris\",2.5969213");
        let zone = read(&text);
        assert_eq!(zone.unit(), 1000.0);
        let origin = [f64::to_radians(46.8), 0.0];
        near(zone.coordinates(origin).unwrap(), [600.0, 2200.0], 1e-9);
        let east = angle(2.0, 20.0, 14.025);
        assert!((zone.datum().prime_meridian() - east).abs() < 1e-10);

        // Three axes in a text of three units: the angle's, for the globe's.
        let texas = NEWER_MAPS[1].replace(
            ",\n       LENGTHUNIT[\"US survey foot\",0.304800609601219]",
            "",
        );
        let origin = [
            f64::to_radians(27.833_333_333_333_33),
            f64::to_radians(-99.0),
        ];
        let feet = 2e6 / 0.304_800_609_601_219;
        let map = read(&texas);
        near(map.coordinates(origin).unwrap(), [feet, 0.0], 1e-6);

        // A degree written short is a degree.
        for short in ["0.0174532925", "0.01745329", "0.017453293"] {
            let text = older("Sinusoidal", &[("central_meridian", "180")])
                .replace("0.0174532925199433", short);
            let longitude = 180f64.to_radians();
            assert_eq!(method(&read(&text)), Method::Sinusoidal { longitude });
        }
    }

    #[test]
    fn a_definition_is_one_text_in_any_spelling() {
        let grid = read(NATIONAL_GRID);
        let round = NATIONAL_GRID.replace('[', "(").replace(']', ")");
        let small = NATIONAL_GRID.to_lowercase();
        let close: String = NATIONAL_GRID.split_whitespace().collect();
        let open = NATIONAL_GRID.replace('[', " [ ").replace(',', " , ");
        let quoted = NATIONAL_GRID.replace("Airy 1830", "Airy \"\"[1830]\"\", (sic");
        for text in [round, small, close, open, quoted] {
            assert_eq!(read(&text), grid, "{text}");
        }
    }

    #[test]
    fn what_is_no_definition_is_refused_where_it_stops_being_one() {
        for (text, at) in [
            ("", 0),
            ("   ", 3),
            ("WGS84", 5),
            ("EPSG:4326", 9),
            ("GEOGCS", 6),
            ("GEOGCS[", 7),
            ("GEOGCS[]", 7),
            ("GEOGCS[\"a\"", 10),
            ("GEOGCS[\"a", 7),
            ("GEOGCS[\"a\")", 10),
            ("GEOGCS[\"a\",]", 11),
            ("GEOGCS[,\"a\"]", 7),
            ("GEOGCS[\"a\"\"]", 7),
            ("GEOGCS[\"a\" \"b\"]", 11),
            ("GEOGCS[\"a\"b]", 10),
            ("GEOGCS[a b]", 9),
            ("GEOGCS[\"a\"]]", 11),
            ("GEOGCS[\"a\"],GEOGCS[\"b\"]", 11),
            ("GEOGCS[\"a\"] x", 12),
            ("[\"a\"]", 0),
            ("\"a\"", 0),
        ] {
            assert_eq!(
                System::parse(text),
                Err(WktError::Malformed { at }),
                "{text:?}"
            );
        }
        // Every beginning of a definition is no definition.
        let whole = NATIONAL_GRID.trim_end();
        for end in 0..whole.len() {
            assert!(matches!(
                System::parse(&whole[..end]),
                Err(WktError::Malformed { .. })
            ));
        }
        let nested = |deep: usize| format!("{}1{}", "A[".repeat(deep), "]".repeat(deep));
        let deep = nested(DEEPEST);
        assert_eq!(System::parse(&deep), Err(WktError::Kind("A")));
        let deeper = nested(DEEPEST + 1);
        let at = 2 * DEEPEST + 1;
        assert_eq!(System::parse(&deeper), Err(WktError::Malformed { at }));
    }

    #[test]
    fn a_definition_that_gives_no_map_says_what_it_lacks() {
        let globe = r#"GEOGCS["g",DATUM["d",SPHEROID["s",6378137,298.25]],PRIMEM["p",0],UNIT["u",0.0174532925]]"#;
        let map = older(
            "Transverse_Mercator",
            &[("latitude_of_origin", "0"), ("central_meridian", "9")],
        );
        let with = |text: &str, from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            text.replace(from, to)
        };
        for (text, error) in [
            (with(globe, "GEOGCS", "GEOCCS"), WktError::Kind("GEOCCS")),
            (with(globe, "GEOGCS", "vert_cs"), WktError::Kind("vert_cs")),
            (
                String::from(r#"COMPD_CS["c",VERT_CS["v"],VERT_CS["w"]]"#),
                WktError::Kind("COMPD_CS"),
            ),
            (
                with(globe, "UNIT[", "DERIVINGCONVERSION[\"turned\"],UNIT["),
                WktError::Kind("DERIVINGCONVERSION"),
            ),
            (with(globe, "DATUM", "DATE"), WktError::Missing("DATUM")),
            (
                with(globe, "SPHEROID", "SPHERE"),
                WktError::Missing("SPHEROID"),
            ),
            (
                with(globe, "6378137", "-6378137"),
                WktError::Number("SPHEROID"),
            ),
            (
                with(globe, "6378137", "infinity"),
                WktError::Number("SPHEROID"),
            ),
            (
                with(globe, "298.25", "\"flat\""),
                WktError::Number("SPHEROID"),
            ),
            (with(globe, "298.25", "2"), WktError::Number("SPHEROID")),
            (
                with(globe, "\"p\",0", "\"p\",181"),
                WktError::Number("PRIMEM"),
            ),
            (with(globe, "0.0174532925", "0"), WktError::Number("UNIT")),
            (
                with(globe, "\"u\",0.0174532925", "\"u\""),
                WktError::Number("UNIT"),
            ),
            (with(&map, "GEOGCS", "GEOCS"), WktError::Missing("GEOGCS")),
            (
                with(&map, "PROJECTION", "PROJ"),
                WktError::Missing("PROJECTION"),
            ),
            (
                with(&map, "Transverse_Mercator", "Krovak"),
                WktError::Projection("Krovak"),
            ),
            (
                with(&map, "\"central_meridian\",9", "\"central_meridian\""),
                WktError::Number("PARAMETER"),
            ),
            (
                with(
                    &map,
                    "UNIT[\"metre\"",
                    "PARAMETER[\"scale_factor\",0],UNIT[\"metre\"",
                ),
                WktError::Number("PROJCS"),
            ),
            (
                with(
                    &map,
                    "UNIT[\"metre\"",
                    "PARAMETER[\"Longitude of origin\",8],UNIT[\"metre\"",
                ),
                WktError::Parameter("Longitude of origin"),
            ),
        ] {
            assert_eq!(System::parse(&text), Err(error), "{text}");
            assert!(!format!("{error}").is_empty());
        }
        assert!(System::parse(globe).is_ok() && System::parse(&map).is_ok());
    }

    /// The text is gone over a bounded number of times, however much of it
    /// there is.
    #[test]
    fn a_long_definition_is_read_in_its_length() {
        let more = "PARAMETER[\"none\",0],".repeat(20_000);
        let map = older("Sinusoidal", &[("central_meridian", "9")]);
        let long = map.replace("PARAMETER", &format!("{more}PARAMETER"));
        assert_eq!(read(&long), read(&map));
        let axes = "AXIS[\"a\",EAST],".repeat(20_000);
        let long = map.replace("UNIT[\"metre\"", &format!("{axes}UNIT[\"metre\""));
        assert_eq!(read(&long), read(&map));
        let commas = format!("A[{}1]", "1,".repeat(200_000));
        assert_eq!(System::parse(&commas), Err(WktError::Kind("A")));
    }
}
