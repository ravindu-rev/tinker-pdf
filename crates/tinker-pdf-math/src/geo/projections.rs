//! Map projections: a latitude and a longitude to a place on the map's plane,
//! and back.
//!
//! Sources: John P. Snyder, *Map Projections — A Working Manual*, U.S.
//! Geological Survey Professional Paper 1395, 1987, whose equation numbers
//! the comments give and whose appendix A holds the worked numbers the tests
//! reproduce; Ordnance Survey, *A Guide to Coordinate Systems in Great
//! Britain*, V3.6, annexes A and C, for the National Grid's; and L. Krüger,
//! *Konforme Abbildung des Erdellipsoids in der Ebene*, 1912, for the
//! transverse Mercator's series, carried to the sixth power of the third
//! flattening.

use super::{
    asinh, atanh, cosh, half_turn, powers, sine_series, sinh, Ellipsoid, FRAC_PI_2, FRAC_PI_4,
    PASSES, PI,
};
use crate::{abs, atan, atan2, cos, exp, ln, sin, sqrt, tan};

/// What the transverse Mercator's first missing term may come to, as a part
/// of the equator's radius: a millimetre on the earth.
const MISSING: f64 = 1.6e-10;

/// The farthest a transverse Mercator reaches from its central meridian, as
/// the inverse hyperbolic tangent of the sine of the arc, whatever the
/// ellipsoid: a sphere's own runs to infinity.
const FARTHEST: f64 = 8.0;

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
    /// latitude past a pole.
    #[must_use]
    pub fn new(ellipsoid: Ellipsoid, method: Method, shift: [f64; 2]) -> Option<Projection> {
        let figure = Figure::of(ellipsoid);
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
    /// `None` for a latitude past a pole and for a place too far from the
    /// central meridian of a transverse Mercator.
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
    })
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

impl Plane {
    fn is_sound(&self) -> bool {
        let numbers: [f64; 2] = match *self {
            Plane::Transverse { radius, start, .. } => [radius, start],
        };
        numbers.iter().all(|number| number.is_finite())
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
        })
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
    /// The radius of the sphere whose meridians are as long as the
    /// ellipsoid's.
    rectifying: f64,
    to_rectified: [f64; 6],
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
            rectifying: a / (1.0 + n)
                * (1.0 + powers(&[0.0, 1.0 / 4.0, 0.0, 1.0 / 64.0, 0.0, 1.0 / 256.0], n)),
            to_rectified: [0.0; 6],
        };
        figure.to_rectified = figure.series(&TO_RECTIFIED);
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

    /// The rectifying latitude: the sphere's as far along its meridian.
    fn rectified(&self, latitude: f64) -> f64 {
        latitude + sine_series(&self.to_rectified, latitude)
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

    /// Every method, on one ellipsoid, with a centre that suits it.
    fn every_method() -> Vec<Method> {
        let (latitude, longitude) = (40f64.to_radians(), (-96f64).to_radians());
        std::vec![Method::TransverseMercator {
            latitude,
            longitude,
            scale: 0.9996,
            south: false,
        },]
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
