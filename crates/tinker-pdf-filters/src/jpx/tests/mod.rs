//! Tests for JPEG 2000. The encoder's are [`analysis`], [`encode`],
//! [`encode_tier1`] and [`encode_tier2`], and each header says what holds it.
//!
//! The decoder's draw on four sources of test material, because ISO/IEC
//! 15444-4's conformance codestreams are not freely redistributable, so no
//! amount of wanting them makes them the answer:
//!
//! a. [`writer`] — a test-only writer of the container and the codestream
//!    headers, which writes what the shipped encoder (`super::encode`) will
//!    not: a header that is wrong. Its code-blocks and packets are the shipped
//!    encoder's.
//! b. The Annex D context tables, transcribed and asserted **one entry at a
//!    time**. Gap 17 proved why this cannot be replaced by a round-trip: a
//!    bijective relabelling of a context array is invisible to one, because
//!    every adaptive state starts identical and an encoder's slot histories
//!    and a decoder's stay in step under *any* permutation. Gap 17 transposed
//!    two of template 0's context bits and T.88 Annex H.1 still decoded to
//!    its published picture byte for byte.
//! c. Committed reference decodes in `tests/jpx_reference.rs` — codestreams
//!    and decoded images produced once by OpenJPEG 2.5.0 in August 2026, with
//!    the commands recorded in that file's header. A dated measurement, which
//!    is all ruling 13 allows and all it ever was: nothing is invoked.
//! d. Gap 23's nineteen real files, as milestone 8's acceptance number.

mod analysis;
mod bounds;
mod code_block_styles;
mod colour;
mod encode;
mod encode_tier1;
mod encode_tier2;
mod headers;
mod packed;
mod parallel;
mod parity;
mod reduced;
mod refusals;
mod tier1;
mod tier2;
mod wavelet;
mod window;
pub(crate) mod writer;

/// The irreversible bound's derivation, which `tests/jpx_encode.rs` takes too.
#[path = "../../../tests/jpx_support/bound.rs"]
mod irreversible;
