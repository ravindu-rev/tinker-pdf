//! Ellipsoids, and positions taken from one datum to another.
//!
//! Sources: Ordnance Survey, *A Guide to Coordinate Systems in Great
//! Britain*, V3.6, annexes B and D, for the two conversions and their worked
//! numbers; OGC 01-009, *Coordinate Transformation Services*, 10.4, for the
//! seven-parameter transformation a definition states.

use super::PASSES;
use crate::{abs, atan2, cos, sin, sqrt};

/// A figure of the earth: an ellipse turned about its shorter axis, or a
/// sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipsoid {
    semi_major: f64,
    flattening: f64,
}

/// A place: its latitude and longitude in radians, north and east positive,
/// and its height above the ellipsoid in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    /// Radians north of the equator.
    pub latitude: f64,
    /// Radians east of the prime meridian.
    pub longitude: f64,
    /// Metres above the ellipsoid.
    pub height: f64,
}

impl Ellipsoid {
    /// WGS 84's.
    pub const WGS84: Ellipsoid = Ellipsoid {
        semi_major: 6_378_137.0,
        flattening: 1.0 / 298.257_223_563,
    };

    /// The ellipsoid whose equator has the radius `semi_major`, in metres, and
    /// whose flattening is one part in `inverse_flattening`; zero is a sphere,
    /// as well-known text writes one.
    ///
    /// `None` for a radius that is not a positive number, for a figure longer
    /// at the poles than across the equator, and for one flatter than one part
    /// in fifteen, which the series here are not carried far enough for. The
    /// earth is flat by one part in 298, and Jupiter by one in 15.4.
    #[must_use]
    pub fn new(semi_major: f64, inverse_flattening: f64) -> Option<Ellipsoid> {
        let flattening = if inverse_flattening == 0.0 {
            0.0
        } else {
            1.0 / inverse_flattening
        };
        let sound =
            semi_major.is_finite() && semi_major > 0.0 && (0.0..=1.0 / 15.0).contains(&flattening);
        sound.then_some(Ellipsoid {
            semi_major,
            flattening,
        })
    }

    /// The radius of the equator, in metres.
    #[must_use]
    pub fn semi_major(&self) -> f64 {
        self.semi_major
    }

    /// How much shorter the polar radius is, as a part of the equator's.
    #[must_use]
    pub fn flattening(&self) -> f64 {
        self.flattening
    }

    /// The square of the eccentricity of the ellipse.
    pub(super) fn squared_eccentricity(&self) -> f64 {
        self.flattening * (2.0 - self.flattening)
    }

    /// The third flattening, `(a − b)/(a + b)`, the series here are in.
    pub(super) fn third_flattening(&self) -> f64 {
        self.flattening / (2.0 - self.flattening)
    }

    /// `position` in metres from the earth's centre: along the axis through
    /// the prime meridian at the equator, the one a quarter turn east of it,
    /// and the one through the north pole.
    #[must_use]
    pub fn geocentric(&self, position: Position) -> [f64; 3] {
        let e2 = self.squared_eccentricity();
        let (up, out) = (sin(position.latitude), cos(position.latitude));
        let normal = self.semi_major / sqrt(1.0 - e2 * up * up);
        let ring = (normal + position.height) * out;
        [
            ring * cos(position.longitude),
            ring * sin(position.longitude),
            (normal * (1.0 - e2) + position.height) * up,
        ]
    }

    /// The position of a point `[x, y, z]` metres from the earth's centre, as
    /// [`Self::geocentric`] gives it.
    #[must_use]
    pub fn geodetic(&self, [x, y, z]: [f64; 3]) -> Position {
        let e2 = self.squared_eccentricity();
        let ring = sqrt(x * x + y * y);
        let longitude = atan2(y, x);
        let mut latitude = atan2(z, ring * (1.0 - e2));
        // Each pass leaves about e² of the error of the one before.
        for _ in 0..PASSES {
            let up = sin(latitude);
            let normal = self.semi_major / sqrt(1.0 - e2 * up * up);
            let next = atan2(z + e2 * normal * up, ring);
            let settled = abs(next - latitude) <= 1e-15;
            latitude = next;
            if settled {
                break;
            }
        }
        let (up, out) = (sin(latitude), cos(latitude));
        let normal = self.semi_major / sqrt(1.0 - e2 * up * up);
        // Whichever of the two is not divided by nearly nothing.
        let height = if abs(out) > 0.5 {
            ring / out - normal
        } else {
            z / up - normal * (1.0 - e2)
        };
        Position {
            latitude,
            longitude,
            height,
        }
    }
}

/// The seven parameters that take positions from one datum to another by a
/// shift, a turn and a change of scale of the space round the earth's centre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SevenParameters {
    /// Metres along each axis.
    pub shift: [f64; 3],
    /// Radians about each axis: how far a position is turned, not the axes.
    pub turn: [f64; 3],
    /// What a length grows by, as a part of itself.
    pub growth: f64,
}

impl SevenParameters {
    /// `point`, metres from the first datum's centre, in the second's.
    #[must_use]
    pub fn apply(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [turn_x, turn_y, turn_z] = self.turn;
        let scale = 1.0 + self.growth;
        [
            scale * (x - turn_z * y + turn_y * z) + self.shift[0],
            scale * (turn_z * x + y - turn_x * z) + self.shift[1],
            scale * (turn_x * y - turn_y * x + z) + self.shift[2],
        ]
    }

    /// The point [`Self::apply`] takes to `point`: solved, not approximated by
    /// the parameters with their signs changed.
    #[must_use]
    pub fn unapply(&self, point: [f64; 3]) -> [f64; 3] {
        let scale = 1.0 + self.growth;
        let mut v = [0.0; 3];
        for axis in 0..3 {
            v[axis] = (point[axis] - self.shift[axis]) / scale;
        }
        // (I + K)⁻¹ = I − (K − K²)/(1 + |r|²), K being the cross product by r.
        let r = self.turn;
        let once = cross(r, v);
        let twice = cross(r, once);
        let part = 1.0 / (1.0 + r[0] * r[0] + r[1] * r[1] + r[2] * r[2]);
        let mut out = [0.0; 3];
        for axis in 0..3 {
            out[axis] = v[axis] - (once[axis] - twice[axis]) * part;
        }
        out
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn angle(degrees: f64, minutes: f64, seconds: f64) -> f64 {
        (degrees + minutes / 60.0 + seconds / 3600.0).to_radians()
    }

    #[track_caller]
    fn near(point: [f64; 3], published: [f64; 3], metres: f64) {
        for (at, stated) in point.iter().zip(published) {
            assert!(
                (at - stated).abs() <= metres,
                "{point:?}; the publication {published:?}"
            );
        }
    }

    /// Ordnance Survey, *A Guide to Coordinate Systems in Great Britain*,
    /// V3.6, annex B: the GRS80 ellipsoid's worked point.
    const CARTESIAN: [f64; 3] = [3_790_644.900, -110_149.210, 5_111_482.970];

    fn place() -> Position {
        Position {
            latitude: angle(53.0, 36.0, 43.1653),
            longitude: -angle(1.0, 39.0, 51.9920),
            height: 299.800,
        }
    }

    /// By the two axes annex A.1 states.
    fn ellipsoid(long: f64, short: f64) -> Ellipsoid {
        Ellipsoid::new(long, long / (long - short)).unwrap()
    }

    #[test]
    fn a_position_becomes_the_published_point_and_back() {
        let grs80 = ellipsoid(6_378_137.0, 6_356_752.314_1);
        near(grs80.geocentric(place()), CARTESIAN, 0.0015);

        let back = grs80.geodetic(CARTESIAN);
        // A ten-thousandth of a second, and a millimetre of height.
        let fine = 0.0001 / 3600.0;
        assert!((back.latitude - place().latitude).to_degrees().abs() <= fine);
        assert!((back.longitude - place().longitude).to_degrees().abs() <= fine);
        assert!((back.height - 299.8).abs() <= 0.0015);
    }

    /// The same guide's annex D: the seven parameters from ETRS89 to OSGB36,
    /// and its point both ways.
    #[test]
    fn the_seven_parameters_move_the_published_point_and_back() {
        let seconds = |seconds: f64| (seconds / 3600.0).to_radians();
        let to_osgb36 = SevenParameters {
            shift: [-446.448, 125.157, -542.060],
            turn: [seconds(-0.1502), seconds(-0.2470), seconds(-0.8421)],
            growth: 20.4894e-6,
        };
        let moved = to_osgb36.apply(CARTESIAN);
        // The guide leaves the turns out of the change of scale, which is a
        // third of a millimetre here.
        near(moved, [3_790_269.549, -110_038.064, 5_111_050.261], 0.0015);
        near(to_osgb36.unapply(moved), CARTESIAN, 1e-8);

        let airy = ellipsoid(6_377_563.396, 6_356_256.909);
        let there = airy.geodetic(moved);
        let fine = 0.0001 / 3600.0;
        let stated = (angle(53.0, 36.0, 42.2972), -angle(1.0, 39.0, 46.5416));
        assert!((there.latitude - stated.0).to_degrees().abs() <= fine);
        assert!((there.longitude - stated.1).to_degrees().abs() <= fine);
        assert!((there.height - 249.950).abs() <= 0.0015);
    }

    #[test]
    fn a_pole_and_the_equator_come_back() {
        for (latitude, longitude, height) in [
            (90.0, 0.0, 12.0),
            (-90.0, 0.0, -3.0),
            (0.0, 180.0, 0.0),
            (0.0, -90.0, 8_000.0),
            (89.999_999, 45.0, 100.0),
        ] {
            let place = Position {
                latitude: f64::to_radians(latitude),
                longitude: f64::to_radians(longitude),
                height,
            };
            let back = Ellipsoid::WGS84.geodetic(Ellipsoid::WGS84.geocentric(place));
            assert!((back.latitude - place.latitude).abs() < 1e-15, "{latitude}");
            // A pole has every longitude.
            if f64::abs(latitude) < 90.0 {
                assert!((back.longitude - place.longitude).abs() < 1e-9);
            }
            assert!((back.height - height).abs() < 1e-8, "{latitude}");
        }
    }

    #[test]
    fn figures_that_are_no_earths_are_refused() {
        assert!(Ellipsoid::new(6_371_000.0, 0.0).is_some(), "a sphere");
        assert!(Ellipsoid::new(71_492_000.0, 15.4).is_some(), "Jupiter");
        for (semi_major, inverse) in [
            (0.0, 298.0),
            (-1.0, 298.0),
            (f64::NAN, 298.0),
            (f64::INFINITY, 298.0),
            (6_378_137.0, 0.5),
            (6_378_137.0, 10.0),
            (6_378_137.0, -298.0),
            (6_378_137.0, f64::NAN),
        ] {
            assert_eq!(Ellipsoid::new(semi_major, inverse), None, "{inverse}");
        }
    }
}
