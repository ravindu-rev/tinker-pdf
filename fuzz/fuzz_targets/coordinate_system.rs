//! A map's coordinate system (`docs/design/geospatial.md`): a definition in
//! well-known text, as a document's `/GCS` carries it, read into a system, and
//! places taken through the system both ways.
//!
//! The text is untrusted input: `Viewport::georeference` reads whatever the
//! file states. What is asserted beyond "it did not panic":
//!
//! - **every refusal is a typed error that points into the text**: a malformed
//!   one names a byte of it, or its end, and one that names something of the
//!   definition's names a part of it;
//! - **a place is a place**: whatever coordinates a system is asked for, the
//!   latitude it answers with is within a quarter turn of the equator and the
//!   longitude within a half turn of the prime meridian; what a map or a datum
//!   answers with is finite; and what is not finite is of no place.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is about **shape**. None asks whether the place is the
//! right one, so a projection that is consistently wrong passes here exactly
//! as a right one does. Where a place is lives in the unit tests of
//! `tinker-pdf-math`'s `geo`, which hold each projection and each conversion
//! to its publication's worked numbers.
//!
//! The input is the definition, whole, read as UTF-8 with a malformed sequence
//! replaced, since a definition is a `&str`: there is no control prefix.
//! `crates/tinker-pdf-math/tests/coordinate_system_seeds.rs` replays every
//! committed seed.
#![no_main]
use libfuzzer_sys::fuzz_target;

use std::f64::consts::{FRAC_PI_2, PI};
use tinker_pdf_math::geo::{Position, System, WktError};

/// Coordinates of maps and of globes, and what is neither.
const COORDINATES: [[f64; 2]; 10] = [
    [0.0, 0.0],
    [500_000.0, 4_649_776.0],
    [-20_037_508.0, 20_037_508.0],
    [2.35, 48.85],
    [-180.0, -90.0],
    [1.0, 1.5],
    [1e-300, -1e-300],
    [1e300, -1e300],
    [f64::INFINITY, 0.0],
    [0.0, f64::NAN],
];

/// Latitudes and longitudes in radians, and what is none.
const PLACES: [[f64; 2]; 8] = [
    [0.0, 0.0],
    [0.85, 0.05],
    [-0.45, -2.9],
    [FRAC_PI_2, 1.0],
    [-FRAC_PI_2, PI],
    [1.3, 40.0],
    [2.0, 0.0],
    [f64::NAN, f64::INFINITY],
];

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let system = match System::parse(&text) {
        Ok(system) => system,
        Err(error) => {
            match error {
                WktError::Malformed { at } => assert!(at <= text.len()),
                WktError::Kind(part)
                | WktError::Projection(part)
                | WktError::Parameter(part)
                | WktError::Number(part) => assert!(text.contains(part)),
                _ => {}
            }
            assert!(!error.to_string().is_empty());
            return;
        }
    };

    let check = |[latitude, longitude]: [f64; 2]| {
        assert!(latitude.abs() <= FRAC_PI_2 && longitude.abs() <= PI);
    };
    for coordinates in COORDINATES {
        let Some(place) = system.place(coordinates) else {
            continue;
        };
        check(place);
        let [latitude, longitude] = place;
        let position = Position {
            latitude,
            longitude,
            height: 0.0,
        };
        if let Some(global) = system.datum().to_wgs84(position) {
            check([global.latitude, global.longitude]);
            assert!(global.height.is_finite());
        }
        if let Some(back) = system.coordinates(place) {
            assert!(back.iter().all(|part| part.is_finite()));
        }
    }
    for place in PLACES {
        if let Some(coordinates) = system.coordinates(place) {
            assert!(coordinates.iter().all(|part| part.is_finite()));
            if let Some(place) = system.place(coordinates) {
                check(place);
            }
        }
    }
});
