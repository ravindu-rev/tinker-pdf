//! Files of form data (`docs/features/forms.md`, *Exchanging form data*): the readers and the
//! writers of FDF (12.7.7) and XFDF over arbitrary bytes, and what a whole FDF file says put into
//! a form.
//!
//! Every input goes to all of the readers, with no control byte: the two formats announce
//! themselves (`%FDF-` and `<?xml`/`<xfdf`), so a seed of either kind is a seed of the other's
//! refusal path too, and a mutation that turns one into the other is one this target wants to
//! see. The form is `tinker_pdf_fuzz::form_data`'s, whose fields are called as those of the seeds
//! are, and so is the host, which has that form for every file that an FDF file has a page of.
//!
//! # What this target checks, and what it does not
//!
//! Beyond "it did not panic, hang or exhaust memory" (ruling 1) -- the walk of a `/Kids` tree,
//! the bounds of the XML reader and what each reader may hand back of a small file, all of which
//! the seeds that are called `shared-…`, `cyclic-…` and `unread-…` begin at:
//!
//! - **What a reader read, the matching writer writes, and the reader reads that as the same.**
//!   For the values of an FDF file, the same fields with the same values as a multiset, since the
//!   writer puts qualified names back into a tree, which may order siblings differently from a
//!   file that interleaved them. For those of an XFDF file, the same with values compared as
//!   text, since XFDF does not distinguish a button's state from a word, and only where the
//!   writer did not refuse a character that XML 1.0 cannot carry. For a whole FDF file, all that
//!   it says beside the values too; what it names of its own and has not got is gone the first
//!   time, and nothing is the second.
//! - A whole FDF file has the values and the annotations that are read without the rest, and is
//!   refused for what the values are. One that is encrypted, and one that is so within another, is
//!   read with the password that the seeds called `encrypted…` have, and is what any other is then.
//! - A file that the form does not take leaves nothing in it. One that it takes leaves the same
//!   fields, beside those that are called after a page of the file and those that the page of a
//!   document within it brings, in a document that opens without repair and has every page and all
//!   the scripts of the file, or no script where the actions of the file were taken out before
//!   (`FdfFile::remove_actions`), wherever a page of it is from; and what the form takes whole, it
//!   takes field by field and page by page.
//!
//! The annotations of an FDF file have a reader of their own, and every input
//! goes to it as well (`fuzz/src/form_annotations.rs`): what it reads is
//! written again in the same bytes, gets into a document once and no more, onto
//! the pages that are meant for it, and is taken out of that as it went in; and
//! what has changed of the document since makes the one that was before the
//! same. The seeds that begin with `annots-` are of it, each named for what it
//! has: a list that holds itself, windows that are each other's, a thousand
//! ways to one object, one long name that many annotations are called by, kinds
//! that no such file may have, names that something else on the page has.
//!
//! It does not check that a reader is right about the files it is given, nor that a field has
//! what the file says of it. Those are `crates/tinker-pdf/tests/form_data.rs` and
//! `form_data_rest.rs` beside it, over fixtures that are written by hand.
//! `form_data_hands_back_no_more_than_its_budget` in `hostile_input.rs` holds the readers to their
//! budgets with files larger than a session makes.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tinker_pdf_fuzz::form_data::exercise(data);
    let _ = tinker_pdf_fuzz::form_annotations::exercise(data);
});
