//! Where on the earth a place is: coordinate systems, and the arithmetic
//! between a map's coordinates, latitudes and longitudes, and another datum's.
//!
//! Design: `docs/design/geospatial.md`.
//!
//! [`System::parse`] reads the well-known text a document defines a system
//! by; [`System::place`] and [`System::coordinates`] go between its
//! coordinates and a latitude and a longitude; [`Datum::to_wgs84`] goes from
//! its datum to WGS 84 where the definition says how. Angles are in radians
//! and lengths in metres except where a definition's own units are named.
//!
//! Every value is the same bits on every target, as the rest of the crate's
//! are: the arithmetic is IEEE 754's and the functions the crate's own.

mod datum;
mod projections;
mod wkt;

pub use datum::{Ellipsoid, Position, SevenParameters};
pub use projections::{Method, Projection};
pub use wkt::{Datum, System, WktError};

use crate::{abs, atan2, exp, ln, sin, sqrt};

use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// The most passes a latitude is looked for in. Every search here closes in by
/// about the squared eccentricity, so that the flattest figure
/// [`Ellipsoid::new`] takes needs some twenty.
const PASSES: usize = 40;

/// The hyperbolic sine. Its error is absolute, about that of `exp`: every use
/// here adds it to something of the order of one.
fn sinh(x: f64) -> f64 {
    let grown = exp(x);
    (grown - 1.0 / grown) * 0.5
}

/// The hyperbolic cosine.
fn cosh(x: f64) -> f64 {
    let grown = exp(x);
    (grown + 1.0 / grown) * 0.5
}

/// The inverse hyperbolic sine.
fn asinh(x: f64) -> f64 {
    let size = abs(x);
    let grown = ln(size + sqrt(size * size + 1.0));
    if x < 0.0 {
        -grown
    } else {
        grown
    }
}

/// The hyperbolic tangent: one, exactly, from where a double tells nothing
/// nearer.
fn tanh(x: f64) -> f64 {
    let size = abs(x);
    let up = if size > 20.0 {
        1.0
    } else {
        let grown = exp(2.0 * size);
        (grown - 1.0) / (grown + 1.0)
    };
    if x < 0.0 {
        -up
    } else {
        up
    }
}

/// The inverse hyperbolic tangent, infinite at -1 and 1 and not a number past
/// them.
///
/// A number an eccentricity multiplies is small, and its own size is what the
/// answer has to be exact to: there the series, to the fifteenth power, is
/// closer than a logarithm of nearly one.
fn atanh(x: f64) -> f64 {
    if abs(x) < 0.1 {
        let square = x * x;
        let mut sum = 0.0;
        let mut power = 15.0;
        while power > 1.0 {
            sum = (sum + 1.0 / power) * square;
            power -= 2.0;
        }
        return x + x * sum;
    }
    ln((1.0 + x) / (1.0 - x)) * 0.5
}

/// The angle whose sine is `x`; the quarter turn nearest where rounding has
/// carried `x` past one.
fn asin(x: f64) -> f64 {
    if x >= 1.0 {
        FRAC_PI_2
    } else if x <= -1.0 {
        -FRAC_PI_2
    } else {
        atan2(x, sqrt((1.0 - x) * (1.0 + x)))
    }
}

/// `angle` brought within half a turn of zero.
fn half_turn(angle: f64) -> f64 {
    if (-PI..=PI).contains(&angle) {
        return angle;
    }
    let turns = crate::trunc(angle / (2.0 * PI));
    let mut left = angle - turns * (2.0 * PI);
    if left > PI {
        left -= 2.0 * PI;
    } else if left < -PI {
        left += 2.0 * PI;
    }
    left
}

/// `Σ cₖ sin 2kx`, the shape every series between two latitudes has, by
/// Clenshaw's recurrence.
fn sine_series(coefficients: &[f64; 6], x: f64) -> f64 {
    let twice = 2.0 * crate::cos(2.0 * x);
    let (mut last, mut before) = (0.0, 0.0);
    for coefficient in coefficients.iter().rev() {
        let next = coefficient + twice * last - before;
        before = last;
        last = next;
    }
    last * sin(2.0 * x)
}

/// A polynomial in `x` without a constant term, by Horner's rule: `terms` from
/// the first power up.
fn powers(terms: &[f64], x: f64) -> f64 {
    terms.iter().rev().fold(0.0, |sum, term| (sum + term) * x)
}
