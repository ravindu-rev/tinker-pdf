//! A content stream interpreted into page objects, spliced and written back
//! (`docs/design/page-objects.md`).
//!
//! The input is a page's content, whole: every byte of it is what the
//! interpreter reads, over fixed resources (`src/objects.rs`) that hold a font,
//! a Type 3 font whose procedures draw, a graphics state, a colour space, a
//! hidden layer, and forms — one of which is the input again, so whatever the
//! input spells is read as a form's content too.
//!
//! # What this target checks, and what it does not
//!
//! **Self-consistency, and that nothing panics, hangs or grows past its cap**:
//!
//! - the operators reported for each stream partition it, from its first byte
//!   to its last;
//! - each operation written back by the token writer reads as the tokens it came
//!   from;
//! - no span of an object is empty, outside its stream or shared with another
//!   object's, and there is a gap on either side of each;
//! - a second reading under a small cap counts the same objects and keeps the
//!   first of them;
//! - a splice with no replacement, and one that replaces every span with its own
//!   bytes, hands the input back borrowed, and one that removes every object
//!   leaves the bytes between them.
//!
//! Nothing here says an object is the right one, that its state is the one it
//! is drawn with, or that a rewritten stream draws what it should: a build that
//! gave every rectangle its neighbour's colour would pass. That is held by the
//! unit tests of `crates/tinker-pdf-content/src/objects.rs`, which compare each
//! object with what a recorder is handed, of `splice.rs` and `emit.rs` beside
//! it, and end to end by `crates/tinker-pdf/tests/page_objects.rs`.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| tinker_pdf_fuzz::objects::check(data));
