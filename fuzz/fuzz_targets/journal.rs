//! The states of an editor's journal, read back over a fixed document
//! (`docs/features/editing.md`, *Undoing and doing again*).
//!
//! The input is what a journal's file has after its head: every state the editor was in,
//! each as what it changed of the one before (`crates/tinker-pdf-cos/src/edit/journal/file.rs`).
//! The head has a digest of the whole that no mutation makes again, so the input is read as
//! one whose digest agrees, and is read as a file too, which has to be refused. The document
//! is `src/journal.rs`'s: two pages, with annotations of which one has a look somebody drew.
//!
//! # What this target checks, and what it does not
//!
//! **That nothing panics, hangs or grows past its cap, and that what was read keeps its
//! word**:
//!
//! - it is written again, and what is written is read as the same journal, over the same
//!   document, and written as the same bytes;
//! - every state it is undone to is there again as it is done again;
//! - it is edited from there as any editor is, through the looks, the layers, the pages and
//!   the trailer that its state is of, and the edit can be undone.
//!
//! Nothing here says that a state that is read is the one that was written: a build whose
//! writer and reader left the same thing out would pass. That is held by
//! `crates/tinker-pdf-cos/tests/journal.rs`, which reads back a journal of every operation
//! there is and compares what each state saves with what it saved. The sizes no input of a
//! session comes to are its too. `crates/tinker-pdf-cos/tests/journal_seeds.rs` writes the
//! seeds and replays them through the same run.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tinker_pdf_fuzz::journal::check(data);
});
