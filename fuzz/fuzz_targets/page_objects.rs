//! A page edited through the facade's page objects
//! (`docs/design/page-objects.md`): read, changed as the input says, saved and
//! read again.
//!
//! The input is a page's content up to its first zero byte, and past it the edits
//! to make (`src/edits.rs`): up to four lists of up to six, each a removal, a
//! matrix, a colour, a blend mode, a dash, a text, a font, a move, a copy or a
//! run of operators, of any object the page or a form on it draws. The page is
//! one of a document `DocumentBuilder` writes, over fixed resources that hold two
//! fonts with programs and one without, an image, a shading, a graphics state, a
//! colour space, and two forms, one of them the content again; a second page
//! draws both forms.
//!
//! # What this target checks, and what it does not
//!
//! **That nothing panics, hangs or grows past its cap, and that an edit keeps
//! its word about what it writes**:
//!
//! - an empty list leaves the editor clean;
//! - a list refused leaves the editor as it was, and so does one that says it
//!   wrote nothing, while one that says what it wrote changed it;
//! - the page not edited draws what it did, whichever of its forms was edited on
//!   the other;
//! - the saved document opens, and its page reads as the editor's did.
//!
//! Nothing here says that an edit drew what it was asked to: a build that moved
//! every object it was to recolour would pass. That is held by
//! `crates/tinker-pdf/tests/page_objects.rs`, which compares each kind of edit
//! with the page built so, and by the unit tests of
//! `crates/tinker-pdf/src/page_objects/`; what reads the content into objects is
//! held by `content_objects` and by what its header names.
//! `crates/tinker-pdf/tests/fuzz_seeds.rs` replays the committed seeds through
//! the same run, and holds each file it saves to the strict validator.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    tinker_pdf_fuzz::edits::check(data);
});
