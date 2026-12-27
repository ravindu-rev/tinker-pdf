//! Optical character recognition: the picture of a page in, what stands on it out.
//!
//! Feature documentation: `docs/design/ocr.md`, which has the stages that a page goes through and
//! where each of them lives.
//!
//! **A leaf** (ruling 8): it takes a [`Raster`] and plain parameters and returns plain values, and
//! knows nothing of pages, fonts or files. What finds the picture that a scan draws, what renders
//! a page and what puts the words that are read into a document is the facade's. It holds no
//! `unsafe` and no third-party crate.
//!
//! **The same on every target** (ruling 4): what is computed here decides what a page is said to
//! say, so what the platform's own maths would round its own way goes through `tinker-pdf-math`,
//! and `cargo xtask libm` holds the crate to that.

#![forbid(unsafe_code)]

mod raster;

pub use raster::{Channels, Raster, RasterError};
