//! What a map shows where: the affine between the positions a
//! [`Registration`] knows and their places.

use super::{GeoMeasure, Registration, SystemKind};
use crate::measure::Viewport;

/// How much less than the other the lesser of a matrix's two stretches may be:
/// under this, it is what rounding left of none at all.
const FLAT: f64 = 1e-12;

/// A turn, in degrees.
const TURN: f64 = 360.0;

/// A map laid on the box that holds it: which place each point shows, and
/// where each place is shown.
///
/// The points are the box's own space's: a page's, for a viewport's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Georeference {
    /// From a point to the numbers `/GPTS` states a place in.
    registered: Affine,
    /// Whether those are a latitude and a longitude.
    geographic: bool,
}

/// Why there is no [`Georeference`], or no answer from one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GeoError {
    /// The viewport has no map: no measure, or one of another kind.
    NoMap,
    /// The map is a scene's, whose positions are points of its own space.
    Scene,
    /// The box has no area, or a corner that is not finite.
    NoArea,
    /// Fewer than three positions have a place, or they are all on one line,
    /// which leaves what is off it unknown.
    Unregistered,
}

impl core::fmt::Display for GeoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            GeoError::NoMap => "there is no map here",
            GeoError::Scene => "the map is a 3D scene's",
            GeoError::NoArea => "the map's box has no area",
            GeoError::Unregistered => {
                "the map states places for fewer than three positions that are not on one line"
            }
        })
    }
}

impl std::error::Error for GeoError {}

impl Viewport {
    /// The map this viewport is a window onto, laid on the page.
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
    /// squares of whose misses add up to least.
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
        let points: Vec<[f64; 2]> = positions
            .iter()
            .map(|[u, v]| [x0 + width * u, y0 + height * v])
            .collect();
        let mut registered = Affine::fit(&points, places).ok_or(GeoError::Unregistered)?;
        let geographic = self
            .system
            .as_ref()
            .is_some_and(|system| system.kind == SystemKind::Geographic);
        // Longitudes jump from 180 to -180, so a map that runs over the
        // antimeridian reads as one of the rest of the world, its east on its
        // left. None is printed so: its longitudes run on.
        if geographic && registered.is_mirrored() {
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
        Ok(Georeference {
            registered,
            geographic,
        })
    }
}

impl Georeference {
    /// The place shown at `(x, y)`, in the numbers `/GPTS` states places in.
    ///
    /// Under a geographic system that is a latitude and a longitude in
    /// degrees, and the longitude goes on past 180 where the map does.
    #[must_use]
    pub fn registered_at(&self, x: f64, y: f64) -> [f64; 2] {
        self.registered.forward([x, y])
    }

    /// Where `place`, given in those numbers, is shown, on the box or off it:
    /// `None` for a map whose places are all on one line.
    ///
    /// Of the longitudes a turn apart, which are one, it takes the one
    /// nearest the middle of the places the map states.
    #[must_use]
    pub fn position_of_registered(&self, place: [f64; 2]) -> Option<[f64; 2]> {
        let [first, mut second] = place;
        let away = second - self.registered.to[1];
        if self.geographic && away.abs() > TURN / 2.0 {
            second -= TURN * (away / TURN).round();
        }
        self.registered.inverse([first, second])
    }
}

/// An affine map of the plane, about the middle of the points it was fitted
/// to: `to + linear · (point − from)`. What it is far from, such as a grid's
/// origin, costs it no figures.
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
