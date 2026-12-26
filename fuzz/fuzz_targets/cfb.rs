//! Compound files ([MS-CFB]): the tables, the chains through them and the
//! directory's tree, and what a caller trusts of them without looking again.
//!
//! Everything in a compound file is found by a number that another part of it
//! states: the sectors of the FAT by the DIFAT, a stream by a chain through the FAT,
//! a small one by a chain through a table that lies in the FAT's chains itself, and
//! an entry by the links of its siblings. Any of them may lead back to where it came
//! from, into what is another's or out of the file, and a file that does is a byte
//! away from one that does not: which is what a mutator finds and an author does not
//! think to write.
//!
//! The control byte picks the cap on entries, in the shape `tar.rs` has and for its
//! reason: a target whose limits are all shipped defaults never explores a refusal.
//!
//! What is asserted beyond "it did not panic":
//!
//! - **What a file's streams hold together is no more than the file is long.** Each
//!   sector is one chain's, so the bound holds however many entries state however
//!   much, and a caller that reads every one of them is held by it.
//! - **A read that succeeds returned exactly the size the entry states**, the same
//!   each time.
//! - **The entries are one tree**: the root first, every other in the storage that has
//!   it among its own, and each found again by its name.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether the bytes are the *stream's*. A reader that followed the wrong chain to a
//! right length satisfies all three. `crates/tinker-pdf-archive/src/cfb/tests.rs`
//! writes files whose every sector says where it is, in both versions and in every
//! order, and compares what comes out.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_archive::cfb::{Archive, EntryError, Kind, Limits};

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    let limits = Limits {
        max_entries: match knobs & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4096,
        },
    };

    let Ok(archive) = Archive::open(body, &limits) else {
        return;
    };
    let entries = archive.entries();
    assert!(
        entries.len() <= limits.max_entries,
        "the entry cap was exceeded rather than refused"
    );
    assert_eq!(entries[0].kind, Kind::Root, "the root is not the first");
    assert_eq!(entries[0].parent, None);

    let mut read = 0;
    for (index, entry) in entries.iter().enumerate() {
        assert_eq!(entry.index, index);
        for child in archive.children(index) {
            assert_eq!(
                child.parent,
                Some(index),
                "in a storage that is not its own"
            );
        }
        if let Some(parent) = entry.parent {
            assert!(parent < index, "an entry stands before its storage");
            let own = &entries[parent].children;
            assert!(own.contains(&index), "a storage has not what is in it");
        }
        match archive.read(index) {
            Ok(bytes) => {
                assert_eq!(entry.kind, Kind::Stream, "a storage was read");
                assert_eq!(
                    bytes.len() as u64,
                    entry.size,
                    "a read returned a length other than the one the entry states"
                );
                assert_eq!(
                    archive.read(index),
                    Ok(bytes.clone()),
                    "twice, and otherwise"
                );
                read += bytes.len();
            }
            Err(EntryError::NoSuchEntry) => {
                panic!("an index taken from the entry list was not an entry")
            }
            Err(_) => {}
        }
    }
    assert!(
        read <= body.len(),
        "{read} bytes of streams in a file of {}",
        body.len()
    );
    // A name is looked for among all of a storage's, so a few of them are asked.
    for entry in entries.iter().take(64).skip(1) {
        let parent = entry.parent.expect("only the root has none");
        let found = archive.child(parent, &entry.name).expect("it is there");
        assert_eq!(found.name.len(), entry.name.len(), "another name was found");
    }

    // The same bytes under the shipped bound, which is the one that ships.
    if let Ok(shipped) = Archive::open(body, &Limits::DEFAULT) {
        for index in 0..shipped.entries().len().min(64) {
            let _ = shipped.read(index);
        }
    }
});
