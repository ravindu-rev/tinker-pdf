//! Map projections: a latitude and a longitude to a place on the map's plane,
//! and back.
//!
//! Sources: John P. Snyder, *Map Projections — A Working Manual*, U.S.
//! Geological Survey Professional Paper 1395, 1987, whose equation numbers
//! the comments give and whose appendix A holds the worked numbers the tests
//! reproduce; Ordnance Survey, *A Guide to Coordinate Systems in Great
//! Britain*, V3.6, annexes A and C, for the National Grid's; E. J. Krakiwsky,
//! D. B. Thomson and R. R. Steeves, *A Manual for Geodetic Coordinate
//! Transformations in the Maritimes*, University of New Brunswick Technical
//! Report 48, 1977, for the double stereographic; and L. Krüger,
//! *Konforme Abbildung des Erdellipsoids in der Ebene*, 1912, for the
//! transverse Mercator's series, carried to the sixth power of the third
//! flattening.

use super::{
    asin, asinh, atanh, cosh, half_turn, powers, sine_series, sinh, tanh, Ellipsoid, FRAC_PI_2,
    FRAC_PI_4, PASSES, PI,
};
use crate::{abs, atan, atan2, cos, exp, ln, sin, sqrt, tan};

/// What the transverse Mercator's first missing term may come to, as a part
/// of the equator's radius: a millimetre on the earth.
const MISSING: f64 = 1.6e-10;

/// The farthest a transverse Mercator reaches from its central meridian, as
/// the inverse hyperbolic tangent of the sine of the arc, whatever the
/// ellipsoid: a sphere's own runs to infinity.
const FARTHEST: f64 = 8.0;

/// How far from the central meridian a Cassini-Soldner reaches, in radians
/// along the parallel: its series are of a few degrees' use.
const NARROW: f64 = 0.2;

/// How the plane of a map is laid over the ellipsoid. Every angle is in
/// radians, longitudes are east of the same meridian as the positions
/// projected, and a scale is what the map's lengths are multiplied by.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Method {
    /// The transverse Mercator (Gauss-Krüger): conformal, true to `scale`
    /// along a meridian.
    TransverseMercator {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
        /// The scale along it.
        scale: f64,
        /// Whether coordinates grow west and south, as in southern Africa,
        /// rather than east and north.
        south: bool,
    },
    /// The Mercator: conformal, true to `scale` along the equator.
    Mercator {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The meridian eastings are counted from.
        longitude: f64,
        /// The scale along the equator.
        scale: f64,
    },
    /// The Mercator, true to scale along a parallel north and south.
    MercatorAtParallel {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The meridian eastings are counted from.
        longitude: f64,
        /// The parallel that is true to scale.
        parallel: f64,
    },
    /// The web's Mercator: a sphere's, of the equator's radius, given the
    /// ellipsoid's latitudes as they are. It is not quite conformal.
    MercatorOnSphere {
        /// The meridian eastings are counted from.
        longitude: f64,
    },
    /// Lambert's conformal conic: true to `scale` along two parallels, or
    /// along one where both are the same.
    LambertConformalConic {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
        /// The two parallels.
        parallels: [f64; 2],
        /// The scale along them.
        scale: f64,
    },
    /// Albers's equal-area conic.
    AlbersEqualArea {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
        /// The parallels true to scale.
        parallels: [f64; 2],
    },
    /// The equidistant conic: true to scale along every meridian.
    EquidistantConic {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
        /// The parallels true to scale.
        parallels: [f64; 2],
    },
    /// The stereographic with a pole at its centre: conformal, true to
    /// `scale` along `parallel`, which may be the pole itself.
    PolarStereographic {
        /// The parallel; its sign says which pole.
        parallel: f64,
        /// The meridian that runs down the map from the north pole, or up it
        /// from the south pole.
        longitude: f64,
        /// The scale along the parallel.
        scale: f64,
    },
    /// The stereographic centred anywhere, through the conformal latitude.
    Stereographic {
        /// The centre's latitude.
        latitude: f64,
        /// The centre's longitude.
        longitude: f64,
        /// The scale at the centre.
        scale: f64,
    },
    /// The double stereographic: the ellipsoid laid conformally on the sphere
    /// that fits it at the centre, and that sphere on the plane. Centred
    /// anywhere but at a pole.
    DoubleStereographic {
        /// The centre's latitude.
        latitude: f64,
        /// The centre's longitude.
        longitude: f64,
        /// The scale at the centre.
        scale: f64,
    },
    /// Lambert's azimuthal equal-area projection.
    LambertAzimuthalEqualArea {
        /// The centre's latitude, which may be a pole's.
        latitude: f64,
        /// The centre's longitude.
        longitude: f64,
    },
    /// Hotine's oblique Mercator (the rectified skew orthomorphic): conformal,
    /// true to `scale` along a line through a point at an azimuth.
    ObliqueMercator {
        /// The point's latitude.
        latitude: f64,
        /// The point's longitude.
        longitude: f64,
        /// The line's azimuth there, clockwise from north.
        azimuth: f64,
        /// The angle the skew grid is turned back by, mostly the azimuth.
        rectified: f64,
        /// The scale along the line.
        scale: f64,
        /// Whether the false coordinates are the point's, rather than those
        /// of where the line crosses the aposphere's equator.
        centred: bool,
    },
    /// Hotine's oblique Mercator along the line through two points.
    ObliqueMercatorThroughPoints {
        /// The latitude the line is nearest true to `scale` at.
        latitude: f64,
        /// The points, each a latitude and a longitude.
        points: [[f64; 2]; 2],
        /// The scale along the line.
        scale: f64,
    },
    /// The American polyconic.
    Polyconic {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
    },
    /// The Cassini-Soldner.
    CassiniSoldner {
        /// The latitude northings are counted from.
        latitude: f64,
        /// The central meridian.
        longitude: f64,
    },
    /// Lambert's cylindrical equal-area projection.
    CylindricalEqualArea {
        /// The parallel true to scale, north and south.
        parallel: f64,
        /// The meridian eastings are counted from.
        longitude: f64,
    },
    /// The sinusoidal (Sanson-Flamsteed) projection.
    Sinusoidal {
        /// The central meridian.
        longitude: f64,
    },
}

/// A map: an ellipsoid, a [`Method`] and the coordinates given to its origin,
/// ready to place points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    method: Method,
    figure: Figure,
    longitude: f64,
    shift: [f64; 2],
    plane: Plane,
}

/// What each method works out once.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plane {
    /// `radius` is the rectifying sphere's times the scale; `start` the
    /// northing of the latitude counted from, `sign` -1 where coordinates grow
    /// west and south.
    Transverse {
        radius: f64,
        start: f64,
        sign: f64,
        /// How far out the series hold: see [`Figure::reach`].
        reach: f64,
        spread: [f64; 6],
        gather: [f64; 6],
    },
    Mercator {
        radius: f64,
        start: f64,
    },
    /// `cone` is the cone's constant, `start` the radius of the parallel
    /// counted from.
    Conic {
        cone: f64,
        start: f64,
        rings: Rings,
    },
    /// `radius` times the closing function is the distance from the pole;
    /// `sign` is 1 for the north pole and -1 for the south.
    Pole {
        radius: f64,
        sign: f64,
    },
    /// A sphere's stereographic. Its longitudes are `growth` of the
    /// ellipsoid's, its isometric latitudes as much and `lift` more.
    Stereographic {
        diameter: f64,
        centre: Direction,
        growth: f64,
        lift: f64,
    },
    /// `stretch` makes the centre true to scale in both directions.
    EqualArea {
        radius: f64,
        stretch: f64,
        centre: Direction,
    },
    /// The equal-area map centred at a pole.
    EqualAreaPole {
        radius: f64,
        sign: f64,
    },
    /// Hotine's constants, `A/B`, `B` and `ln E`, the angle at the aposphere's
    /// equator and the one the grid is turned back by, and where `u` starts.
    Oblique {
        radius: f64,
        growth: f64,
        rise: f64,
        skew: Direction,
        rectified: Direction,
        start: f64,
    },
    Polyconic {
        start: f64,
    },
    Cassini {
        start: f64,
    },
    CylindricalEqualArea {
        scale: f64,
    },
    Sinusoidal,
}

/// How a conic's parallels are spaced.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rings {
    /// `ρ = R·e^(−nψ)`.
    Conformal { radius: f64 },
    /// `ρ = (a/n)·√(C − nq)`.
    EqualArea { constant: f64 },
    /// `ρ = aG − M`.
    Equidistant { height: f64 },
}

/// An angle as its sine and cosine.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Direction {
    sine: f64,
    cosine: f64,
}

impl Direction {
    fn of(angle: f64) -> Direction {
        Direction {
            sine: sin(angle),
            cosine: cos(angle),
        }
    }
}

impl Projection {
    /// The map `method` lays over `ellipsoid`, with `shift` added to its
    /// eastings and northings, in metres.
    ///
    /// `None` where the numbers make no map: a scale that is not positive, a
    /// latitude past a pole, parallels that make a conic a cylinder, an
    /// oblique line along a parallel or through a pole.
    #[must_use]
    pub fn new(ellipsoid: Ellipsoid, method: Method, shift: [f64; 2]) -> Option<Projection> {
        let figure = match method {
            Method::MercatorOnSphere { .. } => {
                Figure::of(Ellipsoid::new(ellipsoid.semi_major(), 0.0)?)
            }
            _ => Figure::of(ellipsoid),
        };
        let (longitude, plane) = plane(&figure, method)?;
        let sound = shift.iter().all(|part| part.is_finite()) && longitude.is_finite();
        (sound && plane.is_sound()).then_some(Projection {
            method,
            figure,
            longitude,
            shift,
            plane,
        })
    }

    /// The method it was made with.
    #[must_use]
    pub fn method(&self) -> Method {
        self.method
    }

    /// Where the place at a latitude and a longitude, in radians, lies on the
    /// map: its easting and its northing in metres, or its westing and its
    /// southing where the map counts that way.
    ///
    /// `None` for a latitude past a pole and for a place the map does not
    /// hold: a pole of a Mercator, the point opposite an azimuthal map's
    /// centre, or one too far from the central meridian of a transverse
    /// Mercator or a Cassini-Soldner.
    #[must_use]
    pub fn forward(&self, latitude: f64, longitude: f64) -> Option<[f64; 2]> {
        if !longitude.is_finite() || !(-FRAC_PI_2..=FRAC_PI_2).contains(&latitude) {
            return None;
        }
        let away = half_turn(longitude - self.longitude);
        let [x, y] = self.plane.forward(&self.figure, latitude, away)?;
        let place = [x + self.shift[0], y + self.shift[1]];
        place.iter().all(|part| part.is_finite()).then_some(place)
    }

    /// The latitude and the longitude, in radians, of a place on the map, the
    /// longitude within half a turn of zero.
    ///
    /// `None` for a point the map draws nothing at.
    #[must_use]
    pub fn inverse(&self, place: [f64; 2]) -> Option<[f64; 2]> {
        let [x, y] = [place[0] - self.shift[0], place[1] - self.shift[1]];
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let [latitude, away] = self.plane.inverse(&self.figure, x, y)?;
        // A rounding past half a turn is the map's own edge.
        let held = abs(latitude) <= FRAC_PI_2 && abs(away) <= PI + 1e-12;
        held.then(|| [latitude, half_turn(self.longitude + away)])
    }
}

/// The central meridian of `method`'s map and its constants.
fn plane(figure: &Figure, method: Method) -> Option<(f64, Plane)> {
    Some(match method {
        Method::TransverseMercator {
            latitude,
            longitude,
            scale,
            south,
        } => {
            let radius = figure.rectifying * positive(scale)?;
            let start = radius * figure.rectified(within(latitude)?);
            let plane = Plane::Transverse {
                radius,
                start,
                sign: if south { -1.0 } else { 1.0 },
                reach: figure.reach()?,
                spread: figure.series(&SPREAD),
                gather: figure.series(&GATHER),
            };
            (longitude, plane)
        }
        Method::Mercator {
            latitude,
            longitude,
            scale,
        } => {
            let radius = figure.a * positive(scale)?;
            let start = radius * figure.isometric(within(latitude)?);
            (longitude, Plane::Mercator { radius, start })
        }
        Method::MercatorAtParallel {
            latitude,
            longitude,
            parallel,
        } => {
            let radius = figure.a * positive(figure.parallel(within(parallel)?))?;
            let start = radius * figure.isometric(within(latitude)?);
            (longitude, Plane::Mercator { radius, start })
        }
        Method::MercatorOnSphere { longitude } => (
            longitude,
            Plane::Mercator {
                radius: figure.a,
                start: 0.0,
            },
        ),
        Method::LambertConformalConic {
            latitude,
            longitude,
            parallels,
            scale,
        } => {
            let [one, other] = apart(parallels)?;
            let (ring, up) = (figure.parallel(one), figure.isometric(one));
            // (15-8), or (15-9)'s sine where the parallels are one.
            let cone = if one == other {
                sin(one)
            } else {
                ln(ring / figure.parallel(other)) / (figure.isometric(other) - up)
            };
            // (15-10) and (15-7).
            let radius = figure.a * positive(scale)? * ring * exp(cone * up) / cone;
            let rings = Rings::Conformal { radius };
            conic(figure, latitude, longitude, cone, rings)?
        }
        Method::AlbersEqualArea {
            latitude,
            longitude,
            parallels,
        } => {
            let [one, other] = apart(parallels)?;
            let (ring, area) = (figure.parallel(one), figure.area(one));
            // (14-14), or (14-6)'s sine.
            let cone = if one == other {
                sin(one)
            } else {
                let far = figure.parallel(other);
                (ring * ring - far * far) / (figure.area(other) - area)
            };
            let constant = ring * ring + cone * area;
            let rings = Rings::EqualArea { constant };
            conic(figure, latitude, longitude, cone, rings)?
        }
        Method::EquidistantConic {
            latitude,
            longitude,
            parallels,
        } => {
            let [one, other] = apart(parallels)?;
            let (ring, arc) = (figure.parallel(one), figure.arc(one) / figure.a);
            // (16-10) and (16-11).
            let cone = if one == other {
                sin(one)
            } else {
                (ring - figure.parallel(other)) / (figure.arc(other) / figure.a - arc)
            };
            let height = ring / cone + arc;
            let rings = Rings::Equidistant { height };
            conic(figure, latitude, longitude, cone, rings)?
        }
        Method::PolarStereographic {
            parallel,
            longitude,
            scale,
        } => polar(figure, parallel, longitude, scale)?,
        Method::Stereographic {
            latitude,
            longitude,
            scale,
        } => {
            if abs(latitude) >= FRAC_PI_2 {
                return polar(figure, latitude, longitude, scale);
            }
            // The conformal latitude, and (21-27), the parts of it that stay.
            let centre = raised(figure.isometric(within(latitude)?));
            let diameter =
                2.0 * figure.a * positive(scale)? * figure.parallel(latitude) / centre.cosine;
            let plane = Plane::Stereographic {
                diameter,
                centre,
                growth: 1.0,
                lift: 0.0,
            };
            (longitude, plane)
        }
        Method::DoubleStereographic {
            latitude,
            longitude,
            scale,
        } => {
            if abs(latitude) >= FRAC_PI_2 {
                return None;
            }
            // (6-3a), (6-4) and (6-3b) of Krakiwsky, Thomson and Steeves.
            let place = Direction::of(latitude);
            let square = place.cosine * place.cosine;
            let growth = sqrt(1.0 + figure.e2 * square * square / (1.0 - figure.e2));
            let sine = place.sine / growth;
            let lift = atanh(sine) - growth * figure.isometric(latitude);
            let centre = Direction {
                sine,
                cosine: sqrt((1.0 - sine) * (1.0 + sine)),
            };
            let sphere = sqrt(figure.normal(latitude) * figure.meridian_radius(latitude));
            let plane = Plane::Stereographic {
                diameter: 2.0 * sphere * positive(scale)?,
                centre,
                growth,
                lift,
            };
            (longitude, plane)
        }
        Method::LambertAzimuthalEqualArea {
            latitude,
            longitude,
        } => {
            // (3-13).
            let radius = figure.a * sqrt(figure.polar * 0.5);
            let plane = if abs(within(latitude)?) == FRAC_PI_2 {
                let sign = if latitude < 0.0 { -1.0 } else { 1.0 };
                Plane::EqualAreaPole { radius, sign }
            } else {
                let centre = Direction::of(figure.authalic(latitude));
                // (24-20).
                let stretch = figure.a * figure.parallel(latitude) / (radius * centre.cosine);
                Plane::EqualArea {
                    radius,
                    stretch,
                    centre,
                }
            };
            (longitude, plane)
        }
        Method::ObliqueMercator {
            latitude,
            longitude,
            azimuth,
            rectified,
            scale,
            centred,
        } => {
            let line = Aposphere::of(figure, latitude, scale)?;
            // (9-37), (9-35), (9-19) and (9-38).
            let skew = asin(sin(azimuth) / line.width);
            let near = ln(line.width + line.lean);
            let turned = asin(sinh(near) * tan(skew)) / line.growth;
            line.plane(
                near - line.growth * line.up,
                skew,
                longitude - turned,
                rectified,
                centred.then_some([latitude, longitude]),
                figure,
            )?
        }
        Method::ObliqueMercatorThroughPoints {
            latitude,
            points: [[near, east], [far, west]],
            scale,
        } => {
            let line = Aposphere::of(figure, latitude, scale)?;
            let growth = line.growth;
            // (9-15) to (9-18), as logarithms.
            let rise = ln(line.width + line.lean) - growth * line.up;
            let near = growth * figure.isometric(within(near)?);
            let far = growth * figure.isometric(within(far)?);
            // (9-20) and (9-21): J and P are hyperbolic tangents.
            let (join, part) = (tanh(rise + (near + far) * 0.5), tanh((near - far) * 0.5));
            let away = half_turn(east - west);
            // (9-22), the meridian midway taken the short way round.
            let middle = west + away * 0.5;
            let turned = atan(join * tan(growth * away * 0.5) / part) / growth;
            let from = middle - turned;
            // (9-23) and (9-24).
            let skew = atan(sin(growth * half_turn(east - from)) / sinh(rise + near));
            let azimuth = asin(line.width * sin(skew));
            line.plane(rise, skew, from, azimuth, None, figure)?
        }
        Method::Polyconic {
            latitude,
            longitude,
        } => {
            let start = figure.arc(within(latitude)?);
            (longitude, Plane::Polyconic { start })
        }
        Method::CassiniSoldner {
            latitude,
            longitude,
        } => {
            let start = figure.arc(within(latitude)?);
            (longitude, Plane::Cassini { start })
        }
        Method::CylindricalEqualArea {
            parallel,
            longitude,
        } => {
            // (10-13).
            let scale = positive(figure.parallel(within(parallel)?))?;
            (longitude, Plane::CylindricalEqualArea { scale })
        }
        Method::Sinusoidal { longitude } => (longitude, Plane::Sinusoidal),
    })
}

/// The latitude on a sphere whose isometric latitude is `up`.
fn raised(up: f64) -> Direction {
    Direction {
        sine: tanh(up),
        cosine: 1.0 / cosh(up),
    }
}

/// `scale` where a map can be drawn at it.
fn positive(scale: f64) -> Option<f64> {
    (scale.is_finite() && scale > 1e-9).then_some(scale)
}

/// `latitude` where it is one.
fn within(latitude: f64) -> Option<f64> {
    (-FRAC_PI_2..=FRAC_PI_2)
        .contains(&latitude)
        .then_some(latitude)
}

/// Two parallels a cone stands on: neither a pole, nor one the other's mirror.
fn apart([one, other]: [f64; 2]) -> Option<[f64; 2]> {
    let inside = |latitude: f64| abs(latitude) < FRAC_PI_2;
    let sound = inside(one) && inside(other) && abs(one + other) > 1e-9;
    // Parallels nearer than this would be told apart by rounding alone.
    let other = if abs(one - other) < 1e-9 { one } else { other };
    sound.then_some([one, other])
}

/// A conic's constants, its northings counted from `latitude`.
fn conic(
    figure: &Figure,
    latitude: f64,
    longitude: f64,
    cone: f64,
    rings: Rings,
) -> Option<(f64, Plane)> {
    let start = rings.radius(figure, cone, within(latitude)?)?;
    Some((longitude, Plane::Conic { cone, start, rings }))
}

/// A polar stereographic's constants: (21-34), or (21-33) at the pole itself.
fn polar(figure: &Figure, parallel: f64, longitude: f64, scale: f64) -> Option<(f64, Plane)> {
    let distance = abs(within(parallel)?);
    if distance == 0.0 {
        return None;
    }
    let sign = if parallel < 0.0 { -1.0 } else { 1.0 };
    let ratio = if FRAC_PI_2 - distance < 1e-9 {
        2.0 / (sqrt(1.0 - figure.e2) * exp(figure.e * atanh(figure.e)))
    } else {
        figure.parallel(distance) / figure.closing(distance)
    };
    let radius = figure.a * positive(scale)? * ratio;
    Some((longitude, Plane::Pole { radius, sign }))
}

impl Rings {
    /// The radius of a parallel, which has the cone constant's sign; `None`
    /// for one the cone never meets.
    fn radius(&self, figure: &Figure, cone: f64, latitude: f64) -> Option<f64> {
        let radius = match *self {
            Rings::Conformal { radius } => radius * exp(-cone * figure.isometric(latitude)),
            Rings::EqualArea { constant } => {
                let left = constant - cone * figure.area(latitude);
                figure.a * sqrt(if left < 0.0 { 0.0 } else { left }) / cone
            }
            Rings::Equidistant { height } => figure.a * height - figure.arc(latitude),
        };
        radius.is_finite().then_some(radius)
    }

    /// The latitude of the parallel of a radius.
    fn latitude(&self, figure: &Figure, cone: f64, radius: f64) -> Option<f64> {
        match *self {
            Rings::Conformal { radius: whole } => {
                let share = radius / whole;
                if share == 0.0 {
                    return Some(if cone > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 });
                }
                Some(figure.latitude_of_isometric(-ln(share) / cone))
            }
            Rings::EqualArea { constant } => {
                let part = radius * cone / figure.a;
                figure.latitude_of_area((constant - part * part) / cone)
            }
            Rings::Equidistant { height } => {
                let arc = figure.a * height - radius;
                Some(figure.latitude_of_arc(arc))
            }
        }
    }
}

/// The constants of Hotine's aposphere that its centre alone settles.
struct Aposphere {
    /// `B` and `A/B`.
    growth: f64,
    radius: f64,
    /// `D`, and `±√(D² − 1)`.
    width: f64,
    lean: f64,
    /// The centre's isometric latitude.
    up: f64,
}

impl Aposphere {
    /// (9-11) to (9-14), for a centre at `latitude`.
    fn of(figure: &Figure, latitude: f64, scale: f64) -> Option<Aposphere> {
        if abs(latitude) >= FRAC_PI_2 {
            return None;
        }
        let Direction { sine, cosine } = Direction::of(latitude);
        let left = 1.0 - figure.e2;
        let square = cosine * cosine;
        let growth = sqrt(1.0 + figure.e2 * square * square / left);
        let bent = 1.0 - figure.e2 * sine * sine;
        let radius = figure.a * positive(scale)? * sqrt(left) / bent;
        let width = growth * sqrt(left) / (cosine * sqrt(bent));
        // At the equator it is one, whatever rounding made of it.
        let width = if width < 1.0 { 1.0 } else { width };
        let lean = sqrt((width - 1.0) * (width + 1.0));
        Some(Aposphere {
            growth,
            radius,
            width,
            lean: if latitude < 0.0 { -lean } else { lean },
            up: figure.isometric(latitude),
        })
    }

    /// The map's constants, from `ln E`, the skew at the aposphere's equator,
    /// the meridian that crosses it and the angle the grid is turned back by.
    fn plane(
        &self,
        rise: f64,
        skew: f64,
        meridian: f64,
        rectified: f64,
        centre: Option<[f64; 2]>,
        figure: &Figure,
    ) -> Option<(f64, Plane)> {
        // A line along the equator or a meridian through the poles makes a
        // map of another kind.
        let mut plane = Plane::Oblique {
            radius: self.radius,
            growth: self.growth,
            rise,
            skew: Direction::of(skew),
            rectified: Direction::of(rectified),
            start: 0.0,
        };
        if let Some([latitude, longitude]) = centre {
            let away = half_turn(longitude - meridian);
            let from = plane.skewed(figure, latitude, away)?[1];
            if let Plane::Oblique { start, .. } = &mut plane {
                *start = from;
            }
        }
        plane.is_sound().then_some((half_turn(meridian), plane))
    }
}

impl Plane {
    fn is_sound(&self) -> bool {
        let numbers: [f64; 4] = match *self {
            Plane::Transverse { radius, start, .. } | Plane::Mercator { radius, start } => {
                [radius, start, 0.0, 0.0]
            }
            Plane::Conic { cone, start, rings } => {
                let of = match rings {
                    Rings::Conformal { radius } => radius,
                    Rings::EqualArea { constant } => constant,
                    Rings::Equidistant { height } => height,
                };
                [1.0 / cone, start, of, 0.0]
            }
            Plane::Pole { radius, sign } | Plane::EqualAreaPole { radius, sign } => {
                [radius, sign, 0.0, 0.0]
            }
            Plane::Stereographic { diameter, lift, .. } => [diameter, lift, 0.0, 0.0],
            Plane::EqualArea {
                radius, stretch, ..
            } => [radius, stretch, 0.0, 0.0],
            Plane::Oblique {
                radius,
                rise,
                skew,
                start,
                ..
            } => [radius, rise, skew.sine + skew.cosine, start],
            Plane::Polyconic { start } | Plane::Cassini { start } => [start, 0.0, 0.0, 0.0],
            Plane::CylindricalEqualArea { scale } => [scale, 0.0, 0.0, 0.0],
            Plane::Sinusoidal => [0.0; 4],
        };
        numbers.iter().all(|number| number.is_finite())
    }

    /// `v` and `u`: across Hotine's line and along it.
    fn skewed(&self, figure: &Figure, latitude: f64, away: f64) -> Option<[f64; 2]> {
        let Plane::Oblique {
            radius,
            growth,
            rise,
            skew,
            ..
        } = *self
        else {
            return None;
        };
        // (9-25) to (9-31), with numerators and denominators over T, which
        // carries them to the poles.
        let height = rise + growth * figure.isometric(latitude);
        let (up, out) = (tanh(height), 1.0 / cosh(height));
        let turned = Direction::of(growth * away);
        let across = up * skew.sine - turned.sine * skew.cosine * out;
        if abs(across) >= 1.0 {
            return None;
        }
        let along = atan2(
            up * skew.cosine + turned.sine * skew.sine * out,
            turned.cosine * out,
        );
        Some([-radius * atanh(across), radius * along])
    }

    fn forward(&self, figure: &Figure, latitude: f64, away: f64) -> Option<[f64; 2]> {
        Some(match *self {
            Plane::Transverse {
                radius,
                start,
                sign,
                reach,
                ref spread,
                ..
            } => {
                let rise = sinh(figure.isometric(latitude));
                let turned = Direction::of(away);
                let ring = sqrt(rise * rise + turned.cosine * turned.cosine);
                let along = atan2(rise, turned.cosine);
                let across = asinh(turned.sine / ring);
                let held = abs(across) <= reach;
                if !held {
                    return None;
                }
                let [more_along, more_across] = complex_series(spread, along, across);
                [
                    sign * radius * (across + more_across),
                    sign * (radius * (along + more_along) - start),
                ]
            }
            Plane::Mercator { radius, start } => {
                [radius * away, radius * figure.isometric(latitude) - start]
            }
            Plane::Conic { cone, start, rings } => {
                let ring = rings.radius(figure, cone, latitude)?;
                let turned = Direction::of(cone * away);
                [ring * turned.sine, start - ring * turned.cosine]
            }
            Plane::Pole { radius, sign } => {
                let ring = radius * figure.closing(sign * latitude);
                let turned = Direction::of(away);
                [ring * turned.sine, -sign * ring * turned.cosine]
            }
            Plane::Stereographic {
                diameter,
                centre,
                growth,
                lift,
            } => {
                let place = raised(growth * figure.isometric(latitude) + lift);
                let turned = Direction::of(growth * away);
                let facing =
                    centre.sine * place.sine + centre.cosine * place.cosine * turned.cosine;
                if 1.0 + facing < 1e-12 {
                    return None;
                }
                let size = diameter / (1.0 + facing);
                [
                    size * place.cosine * turned.sine,
                    size * (centre.cosine * place.sine
                        - centre.sine * place.cosine * turned.cosine),
                ]
            }
            Plane::EqualArea {
                radius,
                stretch,
                centre,
            } => {
                let place = Direction::of(figure.authalic(latitude));
                let turned = Direction::of(away);
                let facing =
                    centre.sine * place.sine + centre.cosine * place.cosine * turned.cosine;
                if 1.0 + facing < 1e-12 {
                    return None;
                }
                // (24-17) to (24-19).
                let size = radius * sqrt(2.0 / (1.0 + facing));
                [
                    size * stretch * place.cosine * turned.sine,
                    size / stretch
                        * (centre.cosine * place.sine - centre.sine * place.cosine * turned.cosine),
                ]
            }
            Plane::EqualAreaPole { radius, sign } => {
                // (24-23), without its difference of near numbers.
                let half = FRAC_PI_4 - sign * figure.authalic(latitude) * 0.5;
                let ring = 2.0 * radius * sin(half);
                let turned = Direction::of(away);
                [ring * turned.sine, -sign * ring * turned.cosine]
            }
            Plane::Oblique {
                rectified, start, ..
            } => {
                let [v, u] = self.skewed(figure, latitude, away)?;
                let u = u - start;
                // (9-33) and (9-34).
                [
                    v * rectified.cosine + u * rectified.sine,
                    u * rectified.cosine - v * rectified.sine,
                ]
            }
            Plane::Polyconic { start } => {
                let slope = tan(latitude);
                if abs(latitude) < 1e-12 {
                    return Some([figure.a * away, -start]);
                }
                if abs(latitude) == FRAC_PI_2 {
                    return Some([0.0, figure.arc(latitude) - start]);
                }
                // (18-2), (18-12) and (18-13), the cosine taken from one by
                // the half angle.
                let ring = figure.normal(latitude) / slope;
                let half = Direction::of(away * sin(latitude) * 0.5);
                [
                    2.0 * ring * half.sine * half.cosine,
                    figure.arc(latitude) - start + 2.0 * ring * half.sine * half.sine,
                ]
            }
            Plane::Cassini { start } => {
                let [x, y] = figure.cassini(latitude, away)?;
                [x, y - start]
            }
            Plane::CylindricalEqualArea { scale } => [
                figure.a * scale * away,
                figure.a * figure.area(latitude) / (2.0 * scale),
            ],
            Plane::Sinusoidal => [
                figure.a * away * figure.parallel(latitude),
                figure.arc(latitude),
            ],
        })
    }

    fn inverse(&self, figure: &Figure, x: f64, y: f64) -> Option<[f64; 2]> {
        Some(match *self {
            Plane::Transverse {
                radius,
                start,
                sign,
                reach,
                ref gather,
                ..
            } => {
                let along = (sign * y + start) / radius;
                let across = sign * x / radius;
                if abs(across) > reach || abs(along) > PI {
                    return None;
                }
                let [less_along, less_across] = complex_series(gather, along, across);
                let (along, across) = (along - less_along, across - less_across);
                let turned = Direction::of(along);
                let swell = sinh(across);
                let ring = sqrt(swell * swell + turned.cosine * turned.cosine);
                [
                    figure.latitude_of_isometric(asinh(turned.sine / ring)),
                    atan2(swell, turned.cosine),
                ]
            }
            Plane::Mercator { radius, start } => [
                figure.latitude_of_isometric((y + start) / radius),
                x / radius,
            ],
            Plane::Conic { cone, start, rings } => {
                let sign = if cone < 0.0 { -1.0 } else { 1.0 };
                let down = start - y;
                let ring = sign * sqrt(x * x + down * down);
                let latitude = rings.latitude(figure, cone, ring)?;
                [latitude, atan2(sign * x, sign * down) / cone]
            }
            Plane::Pole { radius, sign } => {
                let ring = sqrt(x * x + y * y);
                [
                    sign * figure.latitude_of_closing(ring / radius),
                    atan2(x, -sign * y),
                ]
            }
            Plane::Stereographic {
                diameter,
                centre,
                growth,
                lift,
            } => {
                // (21-38), (21-37) and (21-36), `ρ cos χ₁ / 2ak₀m₁` being `ρ`
                // over the diameter.
                let ring = sqrt(x * x + y * y);
                let reach = Direction::of(2.0 * atan(ring / diameter));
                let along = if ring == 0.0 { 0.0 } else { reach.sine / ring };
                let up = reach.cosine * centre.sine + y * along * centre.cosine;
                let turned = atan2(
                    x * along,
                    centre.cosine * reach.cosine - y * along * centre.sine,
                );
                [
                    figure.latitude_of_isometric((atanh(up) - lift) / growth),
                    turned / growth,
                ]
            }
            Plane::EqualArea {
                radius,
                stretch,
                centre,
            } => {
                // (24-26) to (24-29).
                let (x, y) = (x / stretch, y * stretch);
                let ring = sqrt(x * x + y * y);
                let half = ring / (2.0 * radius);
                if half > 1.0 {
                    return None;
                }
                let reach = Direction::of(2.0 * asin(half));
                let along = if ring == 0.0 { 0.0 } else { reach.sine / ring };
                let up = reach.cosine * centre.sine + y * along * centre.cosine;
                [
                    figure.latitude_of_authalic(asin(up)),
                    atan2(
                        x * along,
                        centre.cosine * reach.cosine - y * along * centre.sine,
                    ),
                ]
            }
            Plane::EqualAreaPole { radius, sign } => {
                let ring = sqrt(x * x + y * y);
                let half = ring / (2.0 * radius);
                if half > 1.0 {
                    return None;
                }
                let authalic = FRAC_PI_2 - 2.0 * asin(half);
                [
                    sign * figure.latitude_of_authalic(authalic),
                    atan2(x, -sign * y),
                ]
            }
            Plane::Oblique {
                radius,
                growth,
                rise,
                skew,
                rectified,
                start,
            } => {
                // (9-40) to (9-48).
                let v = x * rectified.cosine - y * rectified.sine;
                let u = y * rectified.cosine + x * rectified.sine + start;
                let height = -v / radius;
                let along = Direction::of(u / radius);
                let (up, out) = (tanh(height), 1.0 / cosh(height));
                let across = along.sine * skew.cosine * out + up * skew.sine;
                if abs(across) >= 1.0 {
                    return None;
                }
                let away = -atan2(
                    up * skew.cosine - along.sine * skew.sine * out,
                    along.cosine * out,
                );
                [
                    figure.latitude_of_isometric((atanh(across) - rise) / growth),
                    away / growth,
                ]
            }
            Plane::Polyconic { start } => return self.polyconic(figure, x, y, start),
            Plane::Cassini { start } => {
                // (13-12): the foot of the perpendicular to the central
                // meridian first, then what the forward series still misses.
                let foot = figure.latitude_of_arc(y + start);
                let mut latitude = foot;
                let mut away = 0.0;
                for _ in 0..PASSES {
                    let [at_x, at_y] = figure.cassini(latitude, away)?;
                    let (left_x, left_y) = (x - at_x, y + start - at_y);
                    if abs(left_x) + abs(left_y) < 1e-9 {
                        break;
                    }
                    away += left_x / (figure.a * figure.parallel(latitude));
                    latitude += left_y / figure.meridian_radius(latitude);
                }
                [latitude, away]
            }
            Plane::CylindricalEqualArea { scale } => [
                figure.latitude_of_area(2.0 * y * scale / figure.a)?,
                x / (figure.a * scale),
            ],
            Plane::Sinusoidal => {
                let latitude = figure.latitude_of_arc(y);
                if abs(latitude) > FRAC_PI_2 {
                    return None;
                }
                let ring = figure.a * figure.parallel(latitude);
                let away = if x == 0.0 { 0.0 } else { x / ring };
                [latitude, away]
            }
        })
    }
}

impl Plane {
    /// The polyconic's inverse: (18-18) to (18-22), Newton's method on the
    /// forward equations.
    fn polyconic(&self, figure: &Figure, x: f64, y: f64, start: f64) -> Option<[f64; 2]> {
        let rise = (y + start) / figure.a;
        let run = x / figure.a;
        // (18-22) at the equator, whose parallel is straight.
        if abs(rise) < 1e-15 {
            return Some([0.0, run]);
        }
        let square = run * run + rise * rise;
        let mut latitude = rise;
        for _ in 0..PASSES {
            if abs(latitude) >= FRAC_PI_2 {
                return None;
            }
            let place = Direction::of(latitude);
            let bent = 1.0 - figure.e2 * place.sine * place.sine;
            let tilt = sqrt(bent) * place.sine / place.cosine;
            let twice = 2.0 * place.sine * place.cosine;
            let arc = figure.arc(latitude) / figure.a;
            let grown = figure.meridian_radius(latitude) / figure.a;
            let sum = arc * arc + square;
            let missed = rise * (tilt * arc + 1.0) - arc - 0.5 * sum * tilt;
            let slope = figure.e2 * twice * (sum - 2.0 * rise * arc) / (4.0 * tilt)
                + (rise - arc) * (tilt * grown - 2.0 / twice)
                - grown;
            let step = missed / slope;
            if !step.is_finite() {
                return None;
            }
            latitude -= step;
            if abs(step) < 1e-15 {
                break;
            }
        }
        if abs(latitude) >= FRAC_PI_2 {
            return None;
        }
        // The angle at the parallel's own centre, from both its sides.
        let sine = sin(latitude);
        let part = tan(latitude) / figure.normal(latitude);
        let turned = atan2(x * part, 1.0 - (y + start - figure.arc(latitude)) * part);
        let away = turned / sine;
        // Newton's method may settle on a point the map does not have there.
        let [at_x, at_y] = self.forward(figure, latitude, away)?;
        let near = abs(at_x - x) + abs(at_y - y) < 1e-6;
        near.then_some([latitude, away])
    }
}

/// The functions of a latitude the projections share, on one ellipsoid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Figure {
    /// The equator's radius.
    a: f64,
    /// The eccentricity, and its square.
    e: f64,
    e2: f64,
    /// The third flattening.
    n: f64,
    /// [`Self::area`] at the north pole.
    polar: f64,
    /// The radius of the sphere whose meridians are as long as the
    /// ellipsoid's.
    rectifying: f64,
    to_rectified: [f64; 6],
    from_rectified: [f64; 6],
}

impl Figure {
    fn of(ellipsoid: Ellipsoid) -> Figure {
        let e2 = ellipsoid.squared_eccentricity();
        let n = ellipsoid.third_flattening();
        let a = ellipsoid.semi_major();
        let mut figure = Figure {
            a,
            e: sqrt(e2),
            e2,
            n,
            polar: 0.0,
            rectifying: a / (1.0 + n)
                * (1.0 + powers(&[0.0, 1.0 / 4.0, 0.0, 1.0 / 64.0, 0.0, 1.0 / 256.0], n)),
            to_rectified: [0.0; 6],
            from_rectified: [0.0; 6],
        };
        figure.polar = figure.area(FRAC_PI_2);
        figure.to_rectified = figure.series(&TO_RECTIFIED);
        figure.from_rectified = figure.series(&FROM_RECTIFIED);
        figure
    }

    /// A series' coefficients on this ellipsoid, from their powers of the
    /// third flattening.
    fn series(&self, table: &[[f64; 6]; 6]) -> [f64; 6] {
        table.map(|row| powers(&row, self.n))
    }

    /// How far from its central meridian the transverse Mercator's series place
    /// a point to within [`MISSING`]: their first missing term is about
    /// `1.1·n⁷·cosh 14η`. `None` where the figure is too flat for them to be
    /// of use a few degrees out.
    fn reach(&self) -> Option<f64> {
        let square = self.n * self.n;
        let missed = 1.1 * square * square * square * self.n;
        let swell = MISSING / missed;
        // The inverse hyperbolic cosine, near enough where it is this large.
        let reach = ln(2.0 * swell) / 14.0;
        if missed == 0.0 || reach > FARTHEST {
            return Some(FARTHEST);
        }
        (reach > 0.1).then_some(reach)
    }

    /// The radius of a parallel as a part of the equator's: (14-15).
    fn parallel(&self, latitude: f64) -> f64 {
        let place = Direction::of(latitude);
        place.cosine / sqrt(1.0 - self.e2 * place.sine * place.sine)
    }

    /// The radius of curvature across the meridian: (4-20).
    fn normal(&self, latitude: f64) -> f64 {
        let up = sin(latitude);
        self.a / sqrt(1.0 - self.e2 * up * up)
    }

    /// The radius of curvature along the meridian: (4-18).
    fn meridian_radius(&self, latitude: f64) -> f64 {
        let up = sin(latitude);
        let bent = 1.0 - self.e2 * up * up;
        self.a * (1.0 - self.e2) / (bent * sqrt(bent))
    }

    /// Snyder's `t`, (15-9): one at the equator, nothing at the north pole,
    /// and in between what a conformal map's distance from the pole grows by.
    fn closing(&self, latitude: f64) -> f64 {
        let bend = self.e * atanh(self.e * sin(latitude));
        tan(FRAC_PI_4 - latitude * 0.5) * exp(bend)
    }

    /// The latitude [`Self::closing`] gives `closing` for: (7-9).
    fn latitude_of_closing(&self, closing: f64) -> f64 {
        let mut latitude = FRAC_PI_2 - 2.0 * atan(closing);
        for _ in 0..PASSES {
            let bend = self.e * atanh(self.e * sin(latitude));
            let next = FRAC_PI_2 - 2.0 * atan(closing * exp(-bend));
            let settled = abs(next - latitude) < 1e-16;
            latitude = next;
            if settled {
                break;
            }
        }
        latitude
    }

    /// The isometric latitude: how far up a Mercator map of a unit equator the
    /// parallel is. Infinite at the poles.
    fn isometric(&self, latitude: f64) -> f64 {
        // Taken north, where the closing function goes to nothing exactly.
        let up = -ln(self.closing(abs(latitude)));
        if latitude < 0.0 {
            -up
        } else {
            up
        }
    }

    fn latitude_of_isometric(&self, isometric: f64) -> f64 {
        let latitude = self.latitude_of_closing(exp(-abs(isometric)));
        if isometric < 0.0 {
            -latitude
        } else {
            latitude
        }
    }

    /// Snyder's `q`, (3-12): twice the area between the equator and the
    /// parallel, as a part of the equator's radius squared, for one radian.
    fn area(&self, latitude: f64) -> f64 {
        let up = sin(latitude);
        let bent = 1.0 - self.e2 * up * up;
        let part = if self.e == 0.0 {
            up
        } else {
            atanh(self.e * up) / self.e
        };
        (1.0 - self.e2) * (up / bent + part)
    }

    /// The area left between the parallel and the north pole, without the
    /// difference of near numbers `q` at the pole less `q` here would be.
    fn cap(&self, latitude: f64) -> f64 {
        let up = sin(latitude);
        let half = sin(FRAC_PI_4 - latitude * 0.5);
        let left = 2.0 * half * half;
        let bent = 1.0 - self.e2 * up * up;
        let part = if self.e == 0.0 {
            left
        } else {
            atanh(self.e * left / (1.0 - self.e2 * up)) / self.e
        };
        left * (1.0 + self.e2 * up) / bent + (1.0 - self.e2) * part
    }

    /// The authalic latitude: the sphere's of the same area, (3-11).
    fn authalic(&self, latitude: f64) -> f64 {
        // From the pole, where the sine is too flat to tell latitudes apart.
        let north = abs(latitude);
        let half = sqrt(self.cap(north) / (2.0 * self.polar));
        let authalic = FRAC_PI_2 - 2.0 * asin(half);
        if latitude < 0.0 {
            -authalic
        } else {
            authalic
        }
    }

    fn latitude_of_authalic(&self, authalic: f64) -> f64 {
        let mut latitude = authalic;
        for _ in 0..PASSES {
            let missed = authalic - self.authalic(latitude);
            latitude += missed;
            // A step past the pole is rounding's.
            latitude = latitude.clamp(-FRAC_PI_2, FRAC_PI_2);
            if abs(missed) < 1e-16 {
                break;
            }
        }
        latitude
    }

    /// The latitude whose [`Self::area`] is `area`; `None` past the poles'.
    fn latitude_of_area(&self, area: f64) -> Option<f64> {
        let part = area / self.polar;
        let held = abs(part) <= 1.0 + 1e-12;
        held.then(|| self.latitude_of_authalic(asin(part)))
    }

    /// The rectifying latitude: the sphere's as far along its meridian.
    fn rectified(&self, latitude: f64) -> f64 {
        latitude + sine_series(&self.to_rectified, latitude)
    }

    /// The length of the meridian from the equator: Snyder's `M`.
    fn arc(&self, latitude: f64) -> f64 {
        self.rectifying * self.rectified(latitude)
    }

    fn latitude_of_arc(&self, arc: f64) -> f64 {
        let rectified = arc / self.rectifying;
        rectified + sine_series(&self.from_rectified, rectified)
    }

    /// Cassini-Soldner's coordinates, the northing from the equator: (13-7)
    /// and (13-8).
    fn cassini(&self, latitude: f64, away: f64) -> Option<[f64; 2]> {
        let place = Direction::of(latitude);
        let across = away * place.cosine;
        let held = abs(across) <= NARROW;
        if !held {
            return None;
        }
        let normal = self.normal(latitude);
        let slope = place.sine / place.cosine;
        let steep = slope * slope;
        let bulge = self.e2 * place.cosine * place.cosine / (1.0 - self.e2);
        let square = across * across;
        let x = normal
            * across
            * (1.0 - steep * square * (1.0 / 6.0 + (8.0 - steep + 8.0 * bulge) * square / 120.0));
        // The tangent, infinite at a pole, times the square of the way across.
        let lean = place.sine * away * across;
        let y = self.arc(latitude)
            + normal * lean * (0.5 + (5.0 - steep + 6.0 * bulge) * square / 24.0);
        Some([x, y])
    }
}

/// `Σ cₖ sin 2k(ξ + iη)`, as its real and imaginary parts.
fn complex_series(coefficients: &[f64; 6], along: f64, across: f64) -> [f64; 2] {
    let step = Direction::of(2.0 * along);
    let (swell, spread) = (sinh(2.0 * across), cosh(2.0 * across));
    let (mut sine, mut cosine) = (step.sine, step.cosine);
    let (mut swollen, mut wide) = (swell, spread);
    let mut sums = [0.0; 2];
    for coefficient in coefficients {
        sums[0] += coefficient * sine * wide;
        sums[1] += coefficient * cosine * swollen;
        (sine, cosine) = (
            sine * step.cosine + cosine * step.sine,
            cosine * step.cosine - sine * step.sine,
        );
        (swollen, wide) = (
            swollen * spread + wide * swell,
            wide * spread + swollen * swell,
        );
    }
    sums
}

/// The rectifying latitude less the geodetic, as sines of twice, four times…
/// the latitude, each coefficient by its powers of the third flattening.
const TO_RECTIFIED: [[f64; 6]; 6] = [
    [-3.0 / 2.0, 0.0, 9.0 / 16.0, 0.0, -3.0 / 32.0, 0.0],
    [0.0, 15.0 / 16.0, 0.0, -15.0 / 32.0, 0.0, 135.0 / 2048.0],
    [0.0, 0.0, -35.0 / 48.0, 0.0, 105.0 / 256.0, 0.0],
    [0.0, 0.0, 0.0, 315.0 / 512.0, 0.0, -189.0 / 512.0],
    [0.0, 0.0, 0.0, 0.0, -693.0 / 1280.0, 0.0],
    [0.0, 0.0, 0.0, 0.0, 0.0, 1001.0 / 2048.0],
];

/// The geodetic latitude less the rectifying, in sines of the rectifying.
const FROM_RECTIFIED: [[f64; 6]; 6] = [
    [3.0 / 2.0, 0.0, -27.0 / 32.0, 0.0, 269.0 / 512.0, 0.0],
    [0.0, 21.0 / 16.0, 0.0, -55.0 / 32.0, 0.0, 6759.0 / 4096.0],
    [0.0, 0.0, 151.0 / 96.0, 0.0, -417.0 / 128.0, 0.0],
    [0.0, 0.0, 0.0, 1097.0 / 512.0, 0.0, -15543.0 / 2560.0],
    [0.0, 0.0, 0.0, 0.0, 8011.0 / 2560.0, 0.0],
    [0.0, 0.0, 0.0, 0.0, 0.0, 293_393.0 / 61440.0],
];

/// The rectifying latitude less the conformal, in sines of the conformal:
/// Krüger's α, which spread the sphere's transverse Mercator into the
/// ellipsoid's.
const SPREAD: [[f64; 6]; 6] = [
    [
        1.0 / 2.0,
        -2.0 / 3.0,
        5.0 / 16.0,
        41.0 / 180.0,
        -127.0 / 288.0,
        7891.0 / 37800.0,
    ],
    [
        0.0,
        13.0 / 48.0,
        -3.0 / 5.0,
        557.0 / 1440.0,
        281.0 / 630.0,
        -1_983_433.0 / 1_935_360.0,
    ],
    [
        0.0,
        0.0,
        61.0 / 240.0,
        -103.0 / 140.0,
        15061.0 / 26880.0,
        167_603.0 / 181_440.0,
    ],
    [
        0.0,
        0.0,
        0.0,
        49561.0 / 161_280.0,
        -179.0 / 168.0,
        6_601_661.0 / 7_257_600.0,
    ],
    [
        0.0,
        0.0,
        0.0,
        0.0,
        34729.0 / 80640.0,
        -3_418_889.0 / 1_995_840.0,
    ],
    [0.0, 0.0, 0.0, 0.0, 0.0, 212_378_941.0 / 319_334_400.0],
];

/// The rectifying latitude less the conformal, in sines of the rectifying:
/// Krüger's β, which gather it back.
const GATHER: [[f64; 6]; 6] = [
    [
        1.0 / 2.0,
        -2.0 / 3.0,
        37.0 / 96.0,
        -1.0 / 360.0,
        -81.0 / 512.0,
        96199.0 / 604_800.0,
    ],
    [
        0.0,
        1.0 / 48.0,
        1.0 / 15.0,
        -437.0 / 1440.0,
        46.0 / 105.0,
        -1_118_711.0 / 3_870_720.0,
    ],
    [
        0.0,
        0.0,
        17.0 / 480.0,
        -37.0 / 840.0,
        -209.0 / 4480.0,
        5569.0 / 90720.0,
    ],
    [
        0.0,
        0.0,
        0.0,
        4397.0 / 161_280.0,
        -11.0 / 504.0,
        -830_251.0 / 7_257_600.0,
    ],
    [
        0.0,
        0.0,
        0.0,
        0.0,
        4583.0 / 161_280.0,
        -108_847.0 / 3_991_680.0,
    ],
    [0.0, 0.0, 0.0, 0.0, 0.0, 20_648_693.0 / 638_668_800.0],
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// Snyder's appendix A states an ellipsoid by its equator and the square
    /// of its eccentricity.
    fn figure(semi_major: f64, squared_eccentricity: f64) -> Ellipsoid {
        let flattening = 1.0 - (1.0 - squared_eccentricity).sqrt();
        Ellipsoid::new(semi_major, 1.0 / flattening).expect("an ellipsoid")
    }

    fn clarke_1866() -> Ellipsoid {
        figure(6_378_206.4, 0.006_768_66)
    }

    fn international() -> Ellipsoid {
        figure(6_378_388.0, 0.006_722_67)
    }

    /// Degrees, minutes and seconds, in radians.
    fn angle(degrees: f64, minutes: f64, seconds: f64) -> f64 {
        let size = degrees.abs() + minutes / 60.0 + seconds / 3600.0;
        size.copysign(degrees).to_radians()
    }

    /// Holds a map to a published point both ways: the plane to `metres`, and
    /// the position the published plane coordinates give to `seconds` of arc.
    #[track_caller]
    fn publishes(
        map: Projection,
        [latitude, longitude]: [f64; 2],
        [x, y]: [f64; 2],
        metres: f64,
        seconds: f64,
    ) {
        let [at_x, at_y] = map.forward(latitude, longitude).expect("on the map");
        assert!(
            (at_x - x).abs() <= metres && (at_y - y).abs() <= metres,
            "forward gives {at_x:.4}, {at_y:.4}; the publication {x}, {y}"
        );
        let [up, out] = map.inverse([x, y]).expect("on the earth");
        let missed = |a: f64, b: f64| (a - b).to_degrees().abs() * 3600.0;
        assert!(
            missed(up, latitude) <= seconds && missed(out, longitude) <= seconds,
            "inverse gives {:.8}, {:.8}; the publication {}, {}",
            up.to_degrees(),
            out.to_degrees(),
            latitude.to_degrees(),
            longitude.to_degrees()
        );
        // What the inverse gives goes back to the point it was given.
        let [back_x, back_y] = map.forward(up, out).expect("on the map");
        assert!(
            (back_x - x).abs() < 1e-7 && (back_y - y).abs() < 1e-7,
            "{x}, {y} comes back as {back_x}, {back_y}"
        );
    }

    fn degrees(latitude: f64, longitude: f64) -> [f64; 2] {
        [latitude.to_radians(), longitude.to_radians()]
    }

    fn map(ellipsoid: Ellipsoid, method: Method) -> Projection {
        Projection::new(ellipsoid, method, [0.0, 0.0]).expect("a map")
    }

    /// Ordnance Survey, *A Guide to Coordinate Systems in Great Britain*,
    /// V3.6, annex C.1 and C.2: a point on the National Grid, to the
    /// millimetre and to a ten-thousandth of a second.
    #[test]
    fn the_national_grid_places_its_published_point() {
        // Airy 1830 by its two axes, as annex A.1 has them.
        let (long, short): (f64, f64) = (6_377_563.396, 6_356_256.909);
        let airy = Ellipsoid::new(long, long / (long - short)).unwrap();
        let grid = Projection::new(
            airy,
            Method::TransverseMercator {
                latitude: 49f64.to_radians(),
                longitude: (-2f64).to_radians(),
                scale: 0.999_601_271_7,
                south: false,
            },
            [400_000.0, -100_000.0],
        )
        .unwrap();
        publishes(
            grid,
            [angle(52.0, 39.0, 27.2531), angle(1.0, 43.0, 4.5177)],
            [651_409.903, 313_177.270],
            0.0015,
            0.0001,
        );
        // Annex D's point, after its change of datum.
        publishes(
            grid,
            [angle(53.0, 36.0, 42.2972), -angle(1.0, 39.0, 46.5416)],
            [422_297.792, 412_878.741],
            0.002,
            0.0001,
        );
    }

    /// Snyder, appendix A, *Transverse Mercator (ellipsoid)*, pages 269 to
    /// 271: a point of UTM zone 18.
    #[test]
    fn the_transverse_mercator_places_its_published_point() {
        let method = |south| Method::TransverseMercator {
            latitude: 0.0,
            longitude: (-75f64).to_radians(),
            scale: 0.9996,
            south,
        };
        let point = degrees(40.5, -73.5);
        publishes(
            map(clarke_1866(), method(false)),
            point,
            [127_106.5, 4_484_124.4],
            0.06,
            0.005,
        );
        // Counted west and south, as the same map is in southern Africa.
        publishes(
            map(clarke_1866(), method(true)),
            point,
            [-127_106.5, -4_484_124.4],
            0.06,
            0.005,
        );
    }

    /// Snyder, appendix A, *Mercator (ellipsoid)*, page 267; and the parallel
    /// 35° made true to scale, where the page has the scale 1.2194146.
    #[test]
    fn the_mercator_places_its_published_points() {
        let point = degrees(35.0, -75.0);
        publishes(
            map(
                clarke_1866(),
                Method::Mercator {
                    latitude: 0.0,
                    longitude: PI,
                    scale: 1.0,
                },
            ),
            point,
            [11_688_673.7, 4_139_145.6],
            0.1,
            0.005,
        );
        publishes(
            map(
                clarke_1866(),
                Method::MercatorAtParallel {
                    latitude: 0.0,
                    longitude: PI,
                    parallel: 35f64.to_radians(),
                },
            ),
            point,
            [11_688_673.7 / 1.219_414_6, 4_139_145.6 / 1.219_414_6],
            0.5,
            0.02,
        );
    }

    /// Open Geospatial Consortium, 17-083r4, *Two Dimensional Tile Matrix Set
    /// and Tile Set Metadata*, 2.0, annex D.1 and D.3: the corner of the web's
    /// square map of the world, and of the ellipsoid's. The first's latitude has
    /// ten decimals of a degree and the second's eight, the last of them two
    /// low, which is three centimetres of northing up there.
    #[test]
    fn the_mercators_of_the_world_reach_their_published_corners() {
        let edge = 20_037_508.342_789_2;
        for (method, latitude, metres) in [
            (
                Method::MercatorOnSphere { longitude: 0.0 },
                85.051_128_779_8,
                0.0001,
            ),
            (
                Method::Mercator {
                    latitude: 0.0,
                    longitude: 0.0,
                    scale: 1.0,
                },
                85.084_059_03,
                0.03,
            ),
        ] {
            let map = map(Ellipsoid::WGS84, method);
            let corner = degrees(latitude, 180.0);
            publishes(map, corner, [edge, edge], metres, 0.000_1);
            let corner = degrees(-latitude, -180.0);
            publishes(map, corner, [-edge, -edge], metres, 0.000_1);
        }
    }

    /// Snyder, appendix A, *Lambert conformal conic (ellipsoid)*, pages 296
    /// to 298.
    #[test]
    fn the_lambert_conformal_conic_places_its_published_point() {
        let two = Method::LambertConformalConic {
            latitude: 23f64.to_radians(),
            longitude: (-96f64).to_radians(),
            parallels: [33f64.to_radians(), 45f64.to_radians()],
            scale: 1.0,
        };
        publishes(
            map(clarke_1866(), two),
            degrees(35.0, -75.0),
            [1_894_410.9, 1_564_649.5],
            0.1,
            0.005,
        );
    }

    /// J. E. Stem, *State Plane Coordinate System of 1983*, NOAA Manual NOS
    /// NGS 5: the stations of figure 4.4b in Wisconsin's south zone, by the
    /// two parallels that define it and by the one, with its scale and its
    /// northing, that appendix C computes from them.
    #[test]
    fn the_lambert_conformal_conic_places_wisconsins_stations() {
        let grs_1980 = Ellipsoid::new(6_378_137.0, 298.257_222_101).unwrap();
        let central = 43.401_240_026_3f64.to_radians();
        let zone = |latitude, parallels, scale, northing| {
            let method = Method::LambertConformalConic {
                latitude,
                longitude: (-90f64).to_radians(),
                parallels,
                scale,
            };
            Projection::new(grs_1980, method, [600_000.0, northing]).unwrap()
        };
        let defined = zone(
            angle(42.0, 0.0, 0.0),
            [angle(42.0, 44.0, 0.0), angle(44.0, 4.0, 0.0)],
            1.0,
            0.0,
        );
        let computed = zone(central, [central; 2], 0.999_932_547_079, 155_664.298_8);
        for (latitude, longitude, northing, easting) in [
            (
                angle(42.0, 33.0, 0.011_50),
                -angle(89.0, 15.0, 56.245_90),
                61_367.006,
                660_318.626,
            ),
            (
                angle(42.0, 31.0, 37.328_88),
                -angle(89.0, 5.0, 58.042_71),
                58_949.532,
                673_994.015,
            ),
            (
                angle(42.0, 31.0, 21.653_60),
                -angle(89.0, 6.0, 3.592_89),
                58_464.485,
                673_872.558,
            ),
        ] {
            for zone in [defined, computed] {
                publishes(
                    zone,
                    [latitude, longitude],
                    [easting, northing],
                    0.000_6,
                    0.000_03,
                );
            }
        }
    }

    /// Snyder, appendix A, *Albers conical equal-area (ellipsoid)*, pages 292
    /// to 294.
    #[test]
    fn the_albers_equal_area_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::AlbersEqualArea {
                    latitude: 23f64.to_radians(),
                    longitude: (-96f64).to_radians(),
                    parallels: [29.5f64.to_radians(), 45.5f64.to_radians()],
                },
            ),
            degrees(35.0, -75.0),
            [1_885_472.7, 1_535_925.0],
            0.1,
            0.005,
        );
    }

    /// Snyder, appendix A, *Equidistant conic (ellipsoid)*, pages 299 to 301.
    #[test]
    fn the_equidistant_conic_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::EquidistantConic {
                    latitude: 23f64.to_radians(),
                    longitude: (-96f64).to_radians(),
                    parallels: [29.5f64.to_radians(), 45.5f64.to_radians()],
                },
            ),
            degrees(35.0, -75.0),
            [1_885_051.9, 1_540_507.6],
            0.1,
            0.005,
        );
    }

    /// Snyder, appendix A, *Stereographic (ellipsoid)*, pages 313 to 317: both
    /// polar examples, by the scale at the pole and by the parallel true to
    /// scale, and the oblique one.
    #[test]
    fn the_stereographic_places_its_published_points() {
        let point = degrees(-75.0, 150.0);
        let polar = |parallel: f64, scale| Method::PolarStereographic {
            parallel: parallel.to_radians(),
            longitude: (-100f64).to_radians(),
            scale,
        };
        // The working rounds `t` to seven figures, 0.1325120, which is worth
        // half a metre here.
        publishes(
            map(international(), polar(-90.0, 0.994)),
            point,
            [-1_573_645.4, -572_760.1],
            0.5,
            0.02,
        );
        publishes(
            map(international(), polar(-71.0, 1.0)),
            point,
            [-1_540_033.6, -560_526.4],
            0.5,
            0.02,
        );
        publishes(
            map(
                clarke_1866(),
                Method::Stereographic {
                    latitude: 40f64.to_radians(),
                    longitude: (-100f64).to_radians(),
                    scale: 0.9999,
                },
            ),
            degrees(30.0, -90.0),
            [971_630.8, -1_063_049.3],
            0.1,
            0.005,
        );
    }

    /// Krakiwsky, Thomson and Steeves, *A Manual for Geodetic Coordinate
    /// Transformations in the Maritimes*, sections 6.3 and 7.3: New
    /// Brunswick's point and Prince Edward Island's.
    #[test]
    fn the_double_stereographic_places_its_published_points() {
        let (long, short): (f64, f64) = (6_378_206.4, 6_356_583.8);
        let clarke = Ellipsoid::new(long, long / (long - short)).unwrap();
        let province = |[latitude, longitude]: [f64; 2], shift| {
            let method = Method::DoubleStereographic {
                latitude,
                longitude,
                scale: 0.999_912,
            };
            Projection::new(clarke, method, shift).unwrap()
        };
        publishes(
            province(degrees(46.5, -66.5), [300_000.0, 800_000.0]),
            [angle(47.0, 3.0, 24.644), -angle(65.0, 29.0, 3.453)],
            [377_164.887, 862_395.774],
            0.02,
            0.0006,
        );
        publishes(
            province(degrees(47.25, -63.0), [700_000.0, 400_000.0]),
            [angle(46.0, 42.0, 28.147), -angle(64.0, 29.0, 34.014)],
            [585_855.446, 340_817.760],
            0.02,
            0.0006,
        );
    }

    /// Snyder, appendix A, *Lambert azimuthal equal-area (ellipsoid)*, pages
    /// 333 to 337: the oblique example and the polar one.
    #[test]
    fn the_lambert_azimuthal_places_its_published_points() {
        let centred = |latitude: f64| Method::LambertAzimuthalEqualArea {
            latitude: latitude.to_radians(),
            longitude: (-100f64).to_radians(),
        };
        publishes(
            map(clarke_1866(), centred(40.0)),
            degrees(30.0, -110.0),
            [-965_932.1, -1_056_814.9],
            0.1,
            0.005,
        );
        // Its own inverse gives 5.0000022° for the longitude: a tenth of a
        // metre is a hundredth of a second here.
        publishes(
            map(international(), centred(90.0)),
            degrees(80.0, 5.0),
            [1_077_459.7, 288_704.5],
            0.1,
            0.01,
        );
    }

    /// Snyder, appendix A, *Oblique Mercator (Hotine ellipsoid)*, pages 274 to
    /// 278: the line through Seattle and Miami, and the Landsat path given by
    /// its azimuth.
    #[test]
    fn the_oblique_mercator_places_its_published_points() {
        let through = Projection::new(
            clarke_1866(),
            Method::ObliqueMercatorThroughPoints {
                latitude: 40f64.to_radians(),
                points: [degrees(47.5, -122.3), degrees(25.7, -80.2)],
                scale: 0.9996,
            },
            [4_000_000.0, 500_000.0],
        )
        .unwrap();
        publishes(
            through,
            degrees(40.8, -74.0),
            [963_436.1, 4_369_142.8],
            0.1,
            0.005,
        );

        // The example stops at u and v, and at the centre's u: turned back by
        // the azimuth, as its (9-33) and (9-34) do.
        let azimuth = 14.339_488_3f64.to_radians();
        let path = |centred| {
            map(
                clarke_1866(),
                Method::ObliqueMercator {
                    latitude: 36f64.to_radians(),
                    longitude: (-77.761_055_8f64).to_radians(),
                    azimuth,
                    rectified: azimuth,
                    scale: 1.0,
                    centred,
                },
            )
        };
        let turned = |u: f64, v: f64| {
            [
                v * azimuth.cos() + u * azimuth.sin(),
                u * azimuth.cos() - v * azimuth.sin(),
            ]
        };
        let point = degrees(38.809_212_8, -76.870_795_3);
        publishes(
            path(false),
            point,
            turned(4_414_439.0, -2_356.3),
            0.15,
            0.005,
        );
        publishes(
            path(true),
            point,
            turned(4_414_439.0 - 4_092_868.9, -2_356.3),
            0.15,
            0.005,
        );
    }

    /// Snyder, appendix A, *Polyconic (ellipsoid)*, pages 304 to 306.
    #[test]
    fn the_polyconic_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::Polyconic {
                    latitude: 30f64.to_radians(),
                    longitude: (-96f64).to_radians(),
                },
            ),
            degrees(40.0, -75.0),
            [1_776_774.5, 1_319_657.8],
            0.1,
            0.005,
        );
    }

    /// Snyder, appendix A, *Cassini (ellipsoid)*, pages 289 and 290.
    #[test]
    fn the_cassini_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::CassiniSoldner {
                    latitude: 40f64.to_radians(),
                    longitude: (-75f64).to_radians(),
                },
            ),
            degrees(43.0, -73.0),
            [163_071.1, 335_127.6],
            0.1,
            0.005,
        );
    }

    /// Snyder, appendix A, *Cylindrical equal-area (ellipsoid)*, pages 281 and
    /// 284, whose point is at 5°: page 281 lists it at 10° and works its
    /// coordinates out at 5°, which is what page 284 finds from them.
    #[test]
    fn the_cylindrical_equal_area_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::CylindricalEqualArea {
                    parallel: 5f64.to_radians(),
                    longitude: (-75f64).to_radians(),
                },
            ),
            degrees(5.0, -78.0),
            [-332_699.8, 554_248.5],
            0.1,
            0.005,
        );
    }

    /// Snyder, appendix A, *Sinusoidal (ellipsoid)*, page 366.
    #[test]
    fn the_sinusoidal_places_its_published_point() {
        publishes(
            map(
                clarke_1866(),
                Method::Sinusoidal {
                    longitude: (-90f64).to_radians(),
                },
            ),
            degrees(-50.0, -75.0),
            [1_075_471.5, -5_540_628.0],
            0.1,
            0.005,
        );
    }

    /// Every method, on one ellipsoid, with a centre that suits it.
    fn every_method() -> Vec<Method> {
        let (latitude, longitude) = (40f64.to_radians(), (-96f64).to_radians());
        let parallels = [33f64.to_radians(), 45f64.to_radians()];
        std::vec![
            Method::TransverseMercator {
                latitude,
                longitude,
                scale: 0.9996,
                south: false,
            },
            Method::Mercator {
                latitude,
                longitude,
                scale: 1.0,
            },
            Method::MercatorAtParallel {
                latitude,
                longitude,
                parallel: parallels[0],
            },
            Method::MercatorOnSphere { longitude },
            Method::LambertConformalConic {
                latitude,
                longitude,
                parallels,
                scale: 1.0,
            },
            Method::LambertConformalConic {
                latitude,
                longitude,
                parallels: [latitude; 2],
                scale: 0.9999,
            },
            Method::AlbersEqualArea {
                latitude,
                longitude,
                parallels,
            },
            Method::EquidistantConic {
                latitude,
                longitude,
                parallels,
            },
            Method::PolarStereographic {
                parallel: 70f64.to_radians(),
                longitude,
                scale: 1.0,
            },
            Method::Stereographic {
                latitude,
                longitude,
                scale: 1.0,
            },
            Method::DoubleStereographic {
                latitude,
                longitude,
                scale: 1.0,
            },
            Method::LambertAzimuthalEqualArea {
                latitude,
                longitude,
            },
            Method::ObliqueMercator {
                latitude,
                longitude,
                azimuth: 1.0,
                rectified: 0.9,
                scale: 1.0,
                centred: true,
            },
            Method::ObliqueMercatorThroughPoints {
                latitude,
                points: [degrees(47.5, -122.3), degrees(25.7, -80.2)],
                scale: 1.0,
            },
            Method::Polyconic {
                latitude,
                longitude,
            },
            Method::CassiniSoldner {
                latitude,
                longitude,
            },
            Method::CylindricalEqualArea {
                parallel: 0.0,
                longitude,
            },
            Method::Sinusoidal { longitude },
        ]
    }

    #[test]
    fn every_method_brings_back_the_places_it_takes() {
        for method in every_method() {
            let map = map(clarke_1866(), method);
            for latitude in [-10.0, 0.0, 20.0, 38.0, 41.0, 60.0] {
                for longitude in [-104.0, -96.0, -92.5, -88.0] {
                    let place = degrees(latitude, longitude);
                    let at = map.forward(place[0], place[1]).expect("on the map");
                    let [up, out] = map.inverse(at).expect("on the earth");
                    let missed = (up - place[0]).abs() + (out - place[1]).abs();
                    assert!(
                        missed < 2e-14,
                        "{method:?} at {latitude}, {longitude}: {missed}"
                    );
                }
            }
        }
    }
}
