//! An archive that is read by ranges, held to the archive that its bytes all together are.

use std::sync::Mutex;

use super::*;
use crate::write::{EntryOptions, Precoded, Writer, Zip64};
use crate::{Archive, ArchiveError, EntryError, Limits, Route, Warning};

/// A source that says what was asked of it, and that may lack a part.
struct Counted {
    bytes: Vec<u8>,
    asked: Mutex<Vec<(u64, u64)>>,
    lacks: Mutex<Option<Range<u64>>>,
}

impl Counted {
    fn new(bytes: &[u8]) -> Arc<Counted> {
        Arc::new(Counted {
            bytes: bytes.to_vec(),
            asked: Mutex::default(),
            lacks: Mutex::default(),
        })
    }

    /// What was asked for since this was asked, each from where to where.
    fn asked(&self) -> Vec<(u64, u64)> {
        std::mem::take(&mut *self.asked.lock().expect("a lock"))
    }

    fn lack(&self, range: Option<Range<u64>>) {
        *self.lacks.lock().expect("a lock") = range;
    }
}

impl Ranges for Counted {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Option<Arc<[u8]>> {
        assert!(
            range.start <= range.end && range.end <= self.len(),
            "{range:?}"
        );
        let mut asked = self.asked.lock().expect("a lock");
        asked.push((range.start, range.end));
        let lacks = self.lacks.lock().expect("a lock").clone();
        if lacks.is_some_and(|lacks| lacks.start < range.end && range.start < lacks.end) {
            return None;
        }
        Some(Arc::from(
            &self.bytes[range.start as usize..range.end as usize],
        ))
    }
}

/// Bytes that no deflater makes smaller, others for each `seed`.
fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2) | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    (0..length).map(next).collect()
}

/// An archive of entries of every kind the writer has, those with a number of `count` each of
/// so many bytes.
fn archive(count: u64, length: usize, zip64: Zip64) -> Vec<u8> {
    let mut zip = Writer::new(Vec::new()).with_zip64(zip64);
    zip.add("mimetype", b"application/epub+zip", &EntryOptions::STORED)
        .expect("an entry");
    for number in 0..count {
        let data = noise(number, length);
        let text = format!("The page of number {number}. ").repeat(1 + length / 20);
        zip.add(&format!("{number}/noise"), &data, &EntryOptions::STORED)
            .expect("an entry");
        zip.add(
            &format!("{number}/text"),
            text.as_bytes(),
            &EntryOptions::DEFLATED,
        )
        .expect("an entry");
        for (name, options) in [
            ("stored", EntryOptions::STORED),
            ("deflated", EntryOptions::DEFLATED),
        ] {
            let at_most = (number % 2 == 0).then_some(length as u64);
            zip.begin(&format!("{number}/{name} in pieces"), at_most, &options)
                .expect("an entry");
            for piece in data.chunks(700) {
                zip.write(piece).expect("a piece");
            }
        }
        zip.add_directory(&format!("{number}/\u{E9}"), &EntryOptions::STORED)
            .expect("an entry");
    }
    zip.finish().expect("an archive")
}

/// What reading each entry of an archive gives.
fn read_all(archive: &mut Archive<'_>) -> Vec<Result<Vec<u8>, EntryError>> {
    let entries = 0..archive.entries().len();
    entries
        .map(|at| archive.read(at).map(Cow::into_owned))
        .collect()
}

/// Holds an archive read by ranges to the same bytes read whole, and says whether it was read
/// so.
#[track_caller]
fn assert_alike(what: &str, bytes: &[u8]) -> bool {
    let limits = Limits {
        max_entries: 1 << 17,
        ..Limits::DEFAULT
    };
    let source = Counted::new(bytes);
    let whole = Archive::open(bytes, &limits);
    let apart = Archive::open_ranges(source.clone(), &limits);
    let (mut whole, mut apart) = match (whole, apart) {
        (Ok(whole), Ok(Some(apart))) => (whole, apart),
        // Nothing by itself says what the archive holds, and what a look at all of it does
        // is not this crate's to begin.
        (whole, Ok(None)) => {
            let is_scanned = |archive: &Archive<'_>| archive.route() == Route::LocalHeaderScan;
            assert!(whole.as_ref().ok().is_none_or(is_scanned), "{what}");
            return false;
        }
        (whole, apart) => {
            assert_eq!(whole.err(), apart.err(), "{what}");
            return true;
        }
    };
    assert_eq!(whole.entries(), apart.entries(), "{what}");
    assert_eq!(whole.warnings(), apart.warnings(), "{what}");
    assert_eq!(whole.route(), apart.route(), "{what}");
    source.asked();
    assert!(read_all(&mut whole) == read_all(&mut apart), "{what}");
    assert_eq!(whole.warnings(), apart.warnings(), "{what}");
    assert_eq!(whole.inflated(), apart.inflated(), "{what}");
    // Each entry once and all of it once, and the two reads of one that something follows.
    let asked = source.asked();
    let longest = 2 * bytes.len() as u64 + 24 * whole.entries().len() as u64;
    let total: u64 = asked.iter().map(|(from, to)| to - from).sum();
    assert!(total <= longest, "{what}: {total} of {}", bytes.len());
    true
}

/// **An archive read by ranges has the entries, the warnings and the data of the same bytes
/// read whole**: archives small and large, with a directory in their last 64 KiB and without,
/// of ZIP64 and with a comment.
#[test]
fn an_archive_read_by_ranges_is_the_archive_read_whole() {
    for zip64 in [Zip64::WhenNeeded, Zip64::Always] {
        for (count, length) in [(0, 0), (1, 3), (3, 900), (12, 20_000), (900, 5)] {
            let bytes = archive(count, length, zip64);
            let what = format!("{count} of {length}, {zip64:?}");
            assert!(assert_alike(&what, &bytes), "{what}");
            let mut commented = bytes.clone();
            let end = commented.len();
            commented[end - 2..].copy_from_slice(&60_000u16.to_le_bytes());
            commented.extend(noise(9, 60_000));
            assert!(assert_alike(&format!("{what}, a comment"), &commented));
        }
    }
    // Every place that the plain end record holds is before 65 535 entries of these.
    let mut zip = Writer::new(Vec::new());
    for at in 0..66_000 {
        let name = format!("an entry with a name of some length, number {at}");
        zip.add(&name, name.as_bytes(), &EntryOptions::STORED)
            .expect("an entry");
    }
    assert!(assert_alike("many", &zip.finish().expect("an archive")));
}

/// **And so has one that is damaged**: cut short anywhere, with a byte of its records changed,
/// with something in front of it or between its entries.
#[test]
fn a_damaged_archive_read_by_ranges_is_the_one_read_whole() {
    let whole = archive(1, 60, Zip64::WhenNeeded);
    let wide = archive(1, 40, Zip64::Always);
    let mut read = 0;
    for (what, bytes) in [("plain", &whole), ("wide", &wide)] {
        for end in (0..bytes.len()).step_by(37) {
            read += usize::from(assert_alike(&format!("{what} cut at {end}"), &bytes[..end]));
        }
        for at in 0..bytes.len() {
            for with in [0xFF, bytes[at] ^ 0x01, bytes[at] ^ 0x08] {
                let mut changed = bytes.clone();
                changed[at] = with;
                let what = format!("{what} with {with:#04x} at {at}");
                read += usize::from(assert_alike(&what, &changed));
            }
        }
        for length in [1, 4, 30, 5_000] {
            let shifted = [noise(3, length), bytes.clone()].concat();
            assert_alike(&format!("{what} behind {length} bytes"), &shifted);
        }
    }
    assert!(read > whole.len(), "{read} of these are read by ranges");
}

/// An entry of an archive that is written here: its name, what its local header has in its
/// extra area, its data, and what is between that and the next entry.
type Spaced<'e> = (&'e str, &'e [u8], &'e [u8], &'e [u8]);

/// An archive of these entries, each stored.
fn spaced(entries: &[Spaced<'_>]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, extra, data, after) in entries {
        let place = out.len() as u32;
        let mut fields = Vec::new();
        for field in [20u16, 0, 0, 0, 0x21] {
            fields.extend_from_slice(&field.to_le_bytes());
        }
        fields.extend_from_slice(&tinker_pdf_filters::crc32(data).to_le_bytes());
        for size in [data.len() as u32; 2] {
            fields.extend_from_slice(&size.to_le_bytes());
        }
        fields.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&LOCAL_SIG);
        out.extend_from_slice(&fields);
        out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(extra);
        out.extend_from_slice(data);
        out.extend_from_slice(after);
        directory.extend_from_slice(&crate::local::CENTRAL_SIG);
        directory.extend_from_slice(&[63, 0]);
        directory.extend_from_slice(&fields);
        directory.extend_from_slice(&[0; 12]);
        directory.extend_from_slice(&place.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(&crate::local::EOCD_SIG);
    out.extend_from_slice(&[0; 4]);
    for _ in 0..2 {
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    }
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

/// **What is asked for of an archive is its end and its first bytes, and then each entry that
/// is read, once and by itself.** Its data ends where the next entry begins, or, where
/// something is between the two, where its header says.
#[test]
fn no_more_is_asked_for_than_the_directory_and_the_entries_that_are_read() {
    let data = [noise(1, 90_000), noise(2, 80_000), noise(3, 70_000)];
    let (gap, extra) = (noise(4, 50_000), noise(5, 9_000));
    let bytes = spaced(&[
        ("a", b"", &data[0], b""),
        ("b", b"", &data[1], &gap),
        ("c", &extra, &data[2], b"."),
        ("d", b"", b"", b""),
    ]);
    let source = Counted::new(&bytes);
    let len = bytes.len() as u64;
    let apart = Archive::open_ranges(source.clone(), &Limits::DEFAULT);
    let mut apart = apart.expect("an archive").expect("a directory");
    assert_eq!(source.asked(), [(0, 256), (len - 65_557, len)]);
    let starts: Vec<u64> = apart
        .entries()
        .iter()
        .map(|entry| entry.header_offset)
        .collect();
    let mut read = |at: usize, expected: &[u8]| {
        assert!(apart.read(at).expect("the entry reads")[..] == *expected);
        source.asked()
    };
    assert_eq!(read(2, &data[2]).len(), 2);
    assert_eq!(read(0, &data[0]), [(starts[0], starts[1])]);
    let end = starts[1] + 31 + data[1].len() as u64;
    let first = starts[1] + 30 + SLACK;
    assert_eq!(read(1, &data[1]), [(starts[1], first), (first, end)]);
    assert_eq!(read(3, b"").len(), 1);
    assert_eq!(apart.warnings(), []);
    assert_alike("spaced", &bytes);
}

/// A directory that is longer than what is read of the end is read from where it begins.
#[test]
fn a_directory_longer_than_the_end_is_read_from_where_it_begins() {
    let bytes = archive(600, 1, Zip64::WhenNeeded);
    let source = Counted::new(&bytes);
    let len = bytes.len() as u64;
    let apart = Archive::open_ranges(source.clone(), &Limits::DEFAULT);
    let apart = apart.expect("an archive").expect("a directory");
    let end = bytes.len() - 22;
    let start = u64::from(le::u32le(&bytes, end + 16).expect("a place"));
    let from = len - 65_557;
    let middle = start + 65_557;
    assert!(middle < from);
    assert_eq!(apart.entries().len(), 1 + 5 * 600);
    let expected = [(0, 256), (from, len), (start, middle), (middle, from)];
    assert_eq!(source.asked(), expected);
}

/// **A range that does not come is no answer that stays**: the archive is not opened without
/// its end, an entry is refused as one that is cut short, and each is read once its bytes are
/// there.
#[test]
fn a_range_that_does_not_come_is_asked_for_again() {
    let bytes = archive(2, 40_000, Zip64::WhenNeeded);
    let source = Counted::new(&bytes);
    let len = bytes.len() as u64;
    for lacks in [0..1, len - 1..len] {
        source.lack(Some(lacks));
        let apart = Archive::open_ranges(source.clone(), &Limits::DEFAULT);
        assert!(matches!(apart, Ok(None)));
    }
    source.lack(None);
    let apart = Archive::open_ranges(source.clone(), &Limits::DEFAULT);
    let mut apart = apart.expect("an archive").expect("a directory");
    let expected = read_all(&mut Archive::open(&bytes[..], &Limits::DEFAULT).expect("one"));
    for (at, expected) in expected.iter().enumerate() {
        let start = apart.entries()[at].header_offset;
        source.lack(Some(start..start + 1));
        assert_eq!(apart.read(at), Err(EntryError::Truncated), "{at}");
        assert_eq!(apart.warnings(), []);
        source.lack(None);
        let read = apart.read(at).map(Cow::into_owned);
        assert!(read == *expected, "{at}");
    }
}

/// What is said of the end of an archive that none is opened by is said of its ranges too.
#[test]
fn an_archive_that_is_refused_is_refused_by_its_ranges() {
    let limits = Limits {
        max_entries: 3,
        ..Limits::DEFAULT
    };
    let bytes = archive(1, 10, Zip64::WhenNeeded);
    let refused = Archive::open_ranges(Counted::new(&bytes), &limits).err();
    assert_eq!(refused, Some(ArchiveError::TooManyEntries));
    // It has six: as many as may be are read, and one more is refused.
    let entries = |max_entries| {
        let limits = Limits {
            max_entries,
            ..Limits::DEFAULT
        };
        let apart = Archive::open_ranges(Counted::new(&bytes), &limits)?;
        Ok(apart.map(|apart| apart.entries().len()))
    };
    assert_eq!(entries(6), Ok(Some(6)));
    assert_eq!(entries(5), Err(ArchiveError::TooManyEntries));
    let mut spanned = bytes;
    let end = spanned.len() - 22;
    spanned[end + 4] = 1;
    let refused = Archive::open_ranges(Counted::new(&spanned), &Limits::DEFAULT).err();
    assert_eq!(refused, Some(ArchiveError::MultiDisk));
}

/// An entry that the directory gives fewer bytes than its data has reads as it does when the
/// archive is here: out of what lies between it and the next, or, where that is far off, out
/// of all of the archive.
#[test]
fn an_entry_that_goes_on_past_its_range_is_read_out_of_all_of_the_archive() {
    let limits = Limits::DEFAULT;
    for (length, takes_all) in [(3_000, false), (9_000, true)] {
        let mut bytes = archive(1, length, Zip64::WhenNeeded);
        let entries = Archive::open(&bytes[..], &limits).expect("one").entries;
        let is_it = |entry: &Entry| entry.name == "0/deflated in pieces";
        let at = entries.iter().position(is_it).expect("the entry");
        let directory = le::find(&bytes, 0, &crate::local::CENTRAL_SIG);
        let before = entries[..at].iter().map(|entry| 46 + entry.name.len());
        let record = directory.expect("a directory") + before.sum::<usize>();
        let place = le::u32le(&bytes, record + 42).map(u64::from);
        assert_eq!(place, Some(entries[at].header_offset));
        bytes[record + 20..record + 24].copy_from_slice(&7u32.to_le_bytes());

        let source = Counted::new(&bytes);
        let apart = Archive::open_ranges(source.clone(), &limits);
        let mut apart = apart.expect("an archive").expect("a directory");
        source.asked();
        let mut whole = Archive::open(&bytes[..], &limits).expect("an archive");
        assert_eq!(apart.read(at), whole.read(at));
        assert!(apart.read(at).is_ok());
        assert_eq!(apart.warnings(), whole.warnings());
        assert!(apart.warnings().contains(&Warning::CompressedSizeDisagrees));
        assert_eq!(apart.inflated(), whole.inflated() * 2);
        let all = (0, bytes.len() as u64);
        assert_eq!(source.asked().contains(&all), takes_all, "{length}");
        assert_alike("a size that is too small", &bytes);
    }
}

/// **What an entry begins with is said by its front**, of an archive that is here and of one
/// that is not, for which no more than that is read; and it is what the entry reads as.
#[test]
fn what_an_entry_begins_with_is_said_by_its_front() {
    let mut zip = Writer::new(Vec::new());
    let text = "What this entry says, over and over. ".repeat(3_000);
    let long = noise(6, 60_000);
    let other = Precoded {
        method: crate::BZIP2,
        crc: 0,
        uncompressed_size: 90,
        coding_flags: 0,
    };
    zip.add("text", text.as_bytes(), &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("noise", &long, &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("stored", &long, &EntryOptions::STORED)
        .expect("an entry");
    zip.add("short", b"short", &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("empty", b"", &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add_precoded("other", b"BZh9", &other, &EntryOptions::STORED)
        .expect("an entry");
    let bytes = zip.finish().expect("an archive");
    let limits = Limits::DEFAULT;
    let mut whole = Archive::open(&bytes[..], &limits).expect("an archive");
    let source = Counted::new(&bytes);
    let apart = Archive::open_ranges(source.clone(), &limits);
    let apart = apart.expect("an archive").expect("a directory");
    source.asked();
    for at in 0..5 {
        let read = whole.read(at).expect("it reads").into_owned();
        for most in [0, 1, 64, 1_000] {
            let expected = Ok(Some(read[..most.min(read.len())].to_vec()));
            assert_eq!(whole.peek(at, most), expected, "{at}: {most}");
            assert_eq!(apart.peek(at, most), expected, "{at}: {most}");
        }
        let asked = source.asked();
        let is_short = |(from, to): &(u64, u64)| to - from <= 30 + SLACK;
        assert!(asked.len() == 4 && asked.iter().all(is_short), "{asked:?}");
    }
    // More than the front of one that is not here has.
    assert_eq!(apart.peek(1, 50_000), Ok(None));
    assert_eq!(whole.peek(1, 50_000), Ok(Some(long[..50_000].to_vec())));
    for archive in [&whole, &apart] {
        assert_eq!(archive.peek(5, 64), Ok(None));
        assert_eq!(archive.peek(6, 64), Err(EntryError::NoSuchEntry));
        assert_eq!(archive.warnings(), []);
    }
    source.lack(Some(0..bytes.len() as u64));
    assert_eq!(apart.peek(0, 64), Err(EntryError::Truncated));
}

/// **An entry is charged without being read what a read of it is charged**, whether that
/// comes to something or not, and one that a read refuses by its record is refused so.
#[test]
fn an_entry_is_charged_without_being_read_what_a_read_of_it_is() {
    let mut zip = Writer::new(Vec::new());
    let other = Precoded {
        method: crate::BZIP2,
        crc: crate::crc32(b"whatever it holds"),
        uncompressed_size: 17,
        coding_flags: 0,
    };
    let unread = Precoded {
        method: 97,
        ..other
    };
    zip.add("deflated", &[7; 5_000], &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("stored", &[8; 5_000], &EntryOptions::STORED)
        .expect("an entry");
    zip.add_precoded("other", b"BZh9", &other, &EntryOptions::STORED)
        .expect("an entry");
    zip.add_precoded("unread", b"wvpk", &unread, &EntryOptions::STORED)
        .expect("an entry");
    zip.add("too large", &[9; 9_000], &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("as large", &[1; 5_000], &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("past the total", &[2; 5_000], &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.add("after it", &[3; 900], &EntryOptions::DEFLATED)
        .expect("an entry");
    let bytes = zip.finish().expect("an archive");
    let limits = Limits {
        max_entry_bytes: 8_000,
        max_inflated_total: 11_000,
        ..Limits::DEFAULT
    };
    let mut read = Archive::open(&bytes[..], &limits).expect("an archive");
    let mut charged = read.clone();
    for at in 0..9 {
        let is_read = read.read_coded(at, |_| Ok(b"whatever it holds".to_vec()));
        let is_charged = charged.charge(at, &[crate::BZIP2]);
        assert_eq!(is_read.map(|_| ()), is_charged, "{at}");
        assert_eq!(read.inflated(), charged.inflated(), "{at}");
    }
    assert_eq!(charged.inflated(), 5_000 + 17 + 5_000 + 900);
    assert_eq!(charged.charge(6, &[]), Err(EntryError::ArchiveBudgetSpent));
    assert_eq!(charged.charge(4, &[]), Err(EntryError::EntryTooLarge));
    assert_eq!(
        charged.charge(3, &[]),
        Err(EntryError::UnsupportedMethod(97))
    );
}

/// The first bytes are what an entry at the front says of its extra area, which a format may
/// be told by.
#[test]
fn the_first_entry_says_what_its_extra_area_is() {
    let bytes = spaced(&[
        ("mimetype", b"", b"a", b""),
        ("b", b"\x07\x00\x00\x00", b"b", b""),
    ]);
    let apart = Archive::open_ranges(Counted::new(&bytes), &Limits::DEFAULT);
    let apart = apart.expect("an archive").expect("a directory");
    assert_eq!(apart.local_extra(0), Some(&[][..]));
    assert_eq!(apart.local_extra(1), Some(&b"\x07\x00\x00\x00"[..]));
    assert_eq!(apart.local_extra(2), None);
}

/// A sink that keeps what is written to it but for long runs of nothing, and reads it back.
#[derive(Default)]
struct Sparse {
    len: u64,
    kept: Vec<(u64, Vec<u8>)>,
}

/// The piece of the entry that is as long as no memory is.
static NOTHING: [u8; 1 << 20] = [0; 1 << 20];

impl std::io::Write for Sparse {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() < NOTHING.len() {
            self.kept.push((self.len, bytes.to_vec()));
        }
        self.len += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Ranges for Sparse {
    fn len(&self) -> u64 {
        self.len
    }

    fn read(&self, range: Range<u64>) -> Option<Arc<[u8]>> {
        assert!(range.end - range.start < 1 << 20, "{range:?}");
        let mut out = vec![0u8; (range.end - range.start) as usize];
        for (at, bytes) in &self.kept {
            let from = range.start.max(*at);
            let to = range.end.min(at + bytes.len() as u64);
            if from < to {
                let part = &bytes[(from - at) as usize..(to - at) as usize];
                out[(from - range.start) as usize..][..part.len()].copy_from_slice(part);
            }
        }
        Some(Arc::from(out))
    }
}

/// **An archive past 4 GiB is written and read back**, by its ranges: the places and the sizes
/// that its ZIP64 records have are where its entries are.
#[test]
fn an_archive_past_4_gib_is_read_by_its_ranges() {
    let mut zip = Writer::new(Sparse::default());
    zip.add("first", b"one", &EntryOptions::STORED)
        .expect("an entry");
    let long = Precoded {
        method: 8,
        crc: 0,
        uncompressed_size: 6 << 30,
        coding_flags: 0,
    };
    zip.begin_precoded("long", None, &long, &EntryOptions::STORED)
        .expect("an entry");
    for _ in 0..4_200 {
        zip.write(&NOTHING).expect("a piece");
    }
    let last = noise(8, 100_000);
    zip.add("last", &last, &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.begin("in pieces", None, &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.write(b"four").expect("a piece");
    let source = Arc::new(zip.finish().expect("an archive"));
    assert!(Ranges::len(&*source) > 4_200 << 20);
    let apart = Archive::open_ranges(source, &Limits::DEFAULT);
    let mut apart = apart.expect("an archive").expect("a directory");
    let sizes: Vec<u64> = apart
        .entries()
        .iter()
        .map(|entry| entry.compressed_size)
        .collect();
    assert_eq!(sizes[..2], [3, 4_200 << 20]);
    assert_eq!(apart.entries()[1].uncompressed_size, 6 << 30);
    assert_eq!(apart.read(0).expect("it reads")[..], *b"one");
    assert!(apart.read(2).expect("it reads")[..] == last[..]);
    assert_eq!(apart.read(3).expect("it reads")[..], *b"four");
    assert_eq!(apart.warnings(), []);
}
