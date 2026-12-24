//! The committed seeds of the `journal` fuzz target, written by the sessions they are the
//! journals of and replayed on stable through the run the target makes
//! (`fuzz/src/journal.rs`), each document they leave held to the validate-on-save helper.

#[path = "../../../fuzz/src/journal.rs"]
mod journal;
mod written_support;

use std::path::{Path, PathBuf};

use tinker_pdf_cos::{Journal, JournalError, WriteOptions};
use written_support::Handed;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/journal")
}

/// The seed each session leaves, by its name.
fn seeds() -> Vec<(String, Vec<u8>)> {
    let sessions = journal::SESSIONS.iter();
    let mut seeds: Vec<(String, Vec<u8>)> = sessions
        .map(|session| (session.name.to_owned(), journal::seed(session)))
        .collect();
    seeds.sort();
    seeds
}

/// A journal's file has one form, so a seed is what its session writes.
#[test]
fn the_committed_seeds_are_what_their_sessions_write() {
    let entries = std::fs::read_dir(corpus()).expect("the committed corpus");
    let mut committed: Vec<(String, Vec<u8>)> = entries
        .map(|entry| entry.expect("an entry"))
        .map(|entry| {
            let bytes = std::fs::read(entry.path()).expect("a seed");
            (entry.file_name().to_string_lossy().into_owned(), bytes)
        })
        .collect();
    committed.sort();
    let names = |seeds: &[(String, Vec<u8>)]| -> Vec<String> {
        seeds.iter().map(|(name, _)| name.clone()).collect()
    };
    let written = seeds();
    assert_eq!(names(&committed), names(&written));
    for ((name, is), (_, written)) in committed.iter().zip(&written) {
        assert!(is == written, "{name} is written otherwise now");
    }
}

/// Every seed is read, and holds to what the target asserts; and the document it leaves is
/// one a reader can hold to the standard.
#[test]
fn every_seed_holds() {
    for (name, seed) in seeds() {
        let editor = journal::check(&seed).unwrap_or_else(|error| panic!("{name}: {error}"));
        let saved = editor.save(&WriteOptions::default());
        let handed = Handed::from(&saved).with_copies(editor.copies());
        written_support::rewritten(&name, journal::document(), handed);
    }
}

/// No beginning of one is the whole of any.
#[test]
fn a_seed_that_is_cut_is_refused() {
    for (name, seed) in seeds() {
        for end in 0..seed.len() {
            let read = journal::check(&seed[..end]).err();
            assert_eq!(read, Some(JournalError::Damaged), "{name}, to {end}");
        }
    }
}

/// One with a byte of it changed is refused or is another journal, which holds to the same.
#[test]
fn every_seed_holds_with_a_byte_changed() {
    let (mut read, mut refused) = (0, 0);
    for (_, seed) in seeds() {
        // Each is run through whole: every seventh of them, in one of three ways.
        for (at, by) in (0..seed.len())
            .step_by(7)
            .zip([0x01, 0x15, 0x80].iter().cycle())
        {
            let mut changed = seed.clone();
            changed[at] ^= by;
            match journal::check(&changed) {
                Ok(_) => read += 1,
                Err(_) => refused += 1,
            }
        }
    }
    assert!(
        read > 0 && refused > 0,
        "{read} are read and {refused} refused"
    );
}

/// The seeds have what the target is for: operations that added objects, changed and deleted
/// them, moved pages and changed the trailer, some of them undone and some let go.
#[test]
fn the_seeds_hold_every_kind_of_change() {
    let journals: Vec<Journal> = seeds()
        .iter()
        .map(|(name, seed)| {
            let editor = journal::check(seed).unwrap_or_else(|error| panic!("{name}: {error}"));
            editor.journal().expect("it keeps one")
        })
        .collect();
    let entries = || journals.iter().flat_map(|journal| &journal.done);
    assert!(entries().any(|entry| !entry.added.is_empty()));
    assert!(entries().any(|entry| !entry.changed.is_empty()));
    assert!(entries().any(|entry| !entry.deleted.is_empty()));
    assert!(entries().any(|entry| entry.pages));
    assert!(entries().any(|entry| entry.trailer));
    assert!(journals.iter().any(|journal| journal.done.is_empty()));
    assert!(journals.iter().any(|journal| !journal.undone.is_empty()));
    assert!(journals.iter().any(|journal| journal.forgotten > 0));
}

#[test]
#[ignore = "writes fuzz/corpus/journal; run it where what a journal's file has in it changes"]
fn write_the_fuzz_seeds() {
    std::fs::create_dir_all(corpus()).expect("the corpus's directory");
    for (name, seed) in seeds() {
        std::fs::write(corpus().join(name), seed).expect("a seed");
    }
}
