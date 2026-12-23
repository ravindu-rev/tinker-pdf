//! A page's paragraphs edited through the facade
//! (`docs/design/text-editing.md`): read, made to say other texts, saved and read
//! again.
//!
//! The input is a page's content up to its first zero byte, and past it what the
//! page's paragraphs are to say (`src/paragraphs.rs`): up to three lists of up to
//! three edits, each of a paragraph by its place or by some of its text, which is
//! to say a text made out of the one it has, with an area beside its own box or
//! none and with faces at hand or none. The page is one of a document
//! `DocumentBuilder` writes, over fixed resources that hold a font of one byte a
//! code, a composite one and one that goes down a column, all cut from a face that
//! draws letters of five scripts and joins some, a font without a program, and two
//! forms, one of them the content again; elements claim the page's first four
//! numbers of marked content, and a second page draws both forms.
//!
//! # What this target checks, and what it does not
//!
//! **That nothing panics, hangs or grows past its cap, and that an edit keeps its
//! word about what it writes**:
//!
//! - every paragraph is of runs the page draws, and one that is to say what it does
//!   leaves the editor clean;
//! - a list refused leaves the editor as it was, and so does one that says it wrote
//!   nothing, while one that says what it wrote changed it;
//! - the page not edited draws what it did, whatever its fonts gained and whichever
//!   of its forms was edited on the other;
//! - the saved document opens, and its page reads as the editor's did, its
//!   paragraphs among them.
//!
//! Nothing here says that a paragraph reads as the text it was given, or stands
//! where it should: a build that wrote every text backwards would pass. That is held
//! by `crates/tinker-pdf/tests/paragraph_edits.rs`, `text_directions.rs`,
//! `text_columns.rs`, `text_statements.rs` and `paragraph_room.rs`, which compare
//! edited pages with typeset ones and read them back, over pages drawn at random too.
//! `crates/tinker-pdf/tests/fuzz_seeds.rs` replays the committed seeds through the
//! same run, and holds each file it saves to the strict validator.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    tinker_pdf_fuzz::paragraphs::check(data);
});
