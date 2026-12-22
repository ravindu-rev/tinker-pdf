//! Annotated content text (`docs/features/creation.md`, *Pages from text*):
//! `DocumentBuilder::add_content_text` over arbitrary bytes, and the document
//! it makes of those it accepts.
//!
//! The input is the text, with no control byte before it; the three small
//! files it may name are `tinker_pdf_fuzz::content_text`'s.
//!
//! # What this target checks, and what it does not
//!
//! Beyond "it did not panic, hang or exhaust memory" (ruling 1), of a text
//! that is refused: the error names a line the text has, and the document is
//! as if the text had never been given. Of one that is accepted: its document
//! opens without repair and has no defect the strict validator finds, it has
//! as many pages as were answered, and each page's content, made a text of its
//! own, has no slip but the names its directives gave -- so what was cut out
//! of it was directives, and nothing else of it was changed.
//!
//! It does not check that a page is what the text says: a directive that
//! turned the wrong page, or a font under another's name, passes here. That is
//! `crates/tinker-pdf/tests/build_text.rs`, which draws each fixture beside
//! the same content made through the builder, and
//! `crates/tinker-pdf-cos/tests/build_text.rs`, which holds each directive to
//! the page and each slip to its line.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tinker_pdf_fuzz::content_text::exercise(data);
});
