//! A book of Mobipocket's family read out of its file (`tinker_pdf::mobi`): the Palm
//! database that it is, the headers in its first record, its metadata, and each record of
//! its text without what stands behind it and as it was before it was compressed.
//!
//! The first bit of the first byte says what the rest is: a file, or what is put into one
//! that holds together, since a mutator that has to keep a list of offsets in step with
//! the records that it changes the lengths of spends its time on the list. Its first two
//! bytes are then how long the first record is, and the rest is that record and one of
//! text; and by the next bit the database is a PalmDOC's.
//!
//! # What this target checks
//!
//! **That nothing panics, hangs or exhausts memory** (ruling 1), and four properties
//! beyond that:
//!
//! - **No record overlaps another**, and none of them the list they are in.
//! - **A compressed record comes to at most five times its length**: ten bytes to a pair
//!   of two, which is the most that one code writes for its own.
//! - **The metadata are no longer than the record they are in.**
//! - **Reading is deterministic**, ruling 4 over the reader: what is asked twice is
//!   answered alike, and all of the text is its records one after another.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether a field is what the format has it be, and a decoded text the one that was
//! written. That is `crates/tinker-pdf/tests/mobi.rs`, whose files are built field by
//! field from the format's published descriptions and whose texts are known.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::mobi::MobiBook;

/// A database of `first` and `text`, its list as it has to be.
fn database(kind: &[u8; 8], first: &[u8], text: &[u8]) -> Vec<u8> {
    let begins = 78 + 2 * 8;
    let mut out = vec![0; 60];
    out.extend_from_slice(kind);
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    for (number, at) in [(0u8, begins), (1, begins + first.len())] {
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, number]);
    }
    [out.as_slice(), first, text].concat()
}

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knob = control.first().copied().unwrap_or(0);
    let file = match (knob & 1, body.split_first_chunk::<2>()) {
        (1, Some((length, rest))) => {
            let length = usize::from(u16::from_be_bytes(*length)).min(rest.len());
            let (first, text) = rest.split_at(length);
            let kind = if knob & 2 == 0 {
                b"BOOKMOBI"
            } else {
                b"TEXtREAd"
            };
            database(kind, first, text)
        }
        _ => body.to_vec(),
    };

    let read = MobiBook::read(file.clone());
    assert_eq!(read, MobiBook::read(file.clone()), "one file, two books");
    let Ok(book) = read else {
        return;
    };
    let mut end = 0;
    for record in &book.database.records {
        assert!(record.range.start >= end && record.range.end <= file.len());
        end = record.range.end;
    }
    let _ = (book.title(), book.encoding());
    if let Ok(metadata) = book.metadata() {
        let length: usize = metadata.iter().map(|record| 8 + record.data.len()).sum();
        let first = book.database.record(0).map_or(0, |bytes| bytes.len());
        assert!(
            length <= first,
            "{length} bytes of metadata in a record of {first}"
        );
    }
    let mut whole = Ok(Vec::new());
    for number in 0..usize::from(book.header.text_records) {
        let text = book.text_record(number);
        if let Ok(text) = &text {
            let stored = book
                .database
                .record(number + 1)
                .map_or(0, |bytes| bytes.len());
            assert!(
                text.len() <= 5 * stored,
                "{stored} bytes came to {}",
                text.len()
            );
        }
        whole = whole.and_then(|mut whole| {
            whole.extend_from_slice(&text?);
            Ok(whole)
        });
    }
    assert_eq!(book.text(), whole, "the text is not its records");
});
