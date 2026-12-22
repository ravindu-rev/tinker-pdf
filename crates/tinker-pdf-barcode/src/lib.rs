//! Barcode symbologies: data in, modules out.
//!
//! Feature documentation: `docs/design/barcodes.md`.
//!
//! **A leaf** (ruling 8): it takes a caller's data and plain options and
//! returns the modules of a symbol, the clear space around them and the text
//! printed with them, and knows nothing of pages, paths or files. It holds no
//! floating point, so a symbol is the same symbol on every target (ruling 9),
//! no `unsafe` and no third-party crate.
//!
//! Every symbology is held to the worked examples of its own specification,
//! transcribed into the tests beside its encoder.

#![forbid(unsafe_code)]

pub mod reed_solomon;
