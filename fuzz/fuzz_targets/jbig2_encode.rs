//! The JBIG2 encoder over pages nobody drew: letters and loose pixels an input
//! places, coded every way the encoder has and held to decode to themselves
//! (ED-27.7, `docs/design/jbig2-symbol-text.md`, "The symbol encoder").
//!
//! The input is carved into fields by `tinker_pdf_fuzz::jbig2_encode`: a page's
//! size, the parameters of the segments a caller may choose for itself, a few
//! letters, where they stand, and the pixels turned over on top of them. Any
//! bytes are a page, so nothing an input says is an error; the letters are
//! there because loose pixels alone hold no shape twice, and a shape held
//! twice is what the symbol encoder is for.
//!
//! Ruling 1: the raster is a caller's and may be anything a page can hold, so
//! an encoder that panics on one, or refuses it, has a bug this target is here
//! to find.
//!
//! # What this target checks, and what it does not
//!
//! Every output is decoded by this crate's decoder, which has to find nothing
//! to step over, and is held to the pixels it was coded from:
//!
//! - the page by `jbig2_page`, as one region and as symbols, under the least
//!   work a reader of it allows; and symbols only where they are shorter by
//!   more than the input says a second stream costs, the one region's own
//!   bytes everywhere else;
//! - the page as one generic region at the input's template, prediction and
//!   adaptive pixels;
//! - the letters as a dictionary at the same, and a text region that draws them
//!   where they stand in the strips, from the offset and the start the input
//!   names.
//!
//! The one refusal there is, `BadAdaptivePixel`, comes exactly where a pixel
//! the template uses is outside T.88 Figure 7's field.
//!
//! A clause the encoder and the decoder misread alike passes here: what holds
//! them to T.88 is Annex H.1's published bytes, in
//! `crates/tinker-pdf-filters/tests/jbig2_annex_h.rs`. Nor does it ask whether
//! a page could be coded in fewer bytes. The seeds are replayed on stable by
//! `crates/tinker-pdf-filters/tests/jbig2_encode_seeds.rs`.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tinker_pdf_fuzz::jbig2_encode::exercise(data);
});
