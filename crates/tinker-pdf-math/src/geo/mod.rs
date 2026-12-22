//! Where on the earth a place is: the arithmetic between a latitude and a
//! longitude on one datum and on another.
//!
//! Design: `docs/design/geospatial.md`.
//!
//! Angles are in radians and lengths in metres. Every value is the same bits
//! on every target, as the rest of the crate's are: the arithmetic is IEEE
//! 754's and the functions the crate's own.

mod datum;

pub use datum::{Ellipsoid, Position, SevenParameters};

/// The most passes a latitude is looked for in. Every search here closes in by
/// about the squared eccentricity, so that the flattest figure
/// [`Ellipsoid::new`] takes needs some twenty.
const PASSES: usize = 40;
