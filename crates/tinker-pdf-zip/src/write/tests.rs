//! The writer held to APPNOTE's layouts and to this crate's own reader.

use std::io::{self, Write};

use tinker_pdf_filters::{crc32, deflate};

use super::*;
use crate::{dir, le, Archive, Entry, Limits, Method, Route, Warning};

/// Data of `length` bytes that a deflater makes something of, another for each `seed`.
fn text(seed: usize, length: usize) -> Vec<u8> {
    let words = [
        "river ",
        "stone ",
        "every ",
        "lamp\n",
        "0123456789",
        "a",
        "\u{E9}t\u{E9} ",
    ];
    let mut out = Vec::with_capacity(length + 16);
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    while out.len() < length {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        out.extend_from_slice(words[(state >> 16) % words.len()].as_bytes());
    }
    out.truncate(length);
    out
}

/// Data that gets no smaller.
fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    (0..length).map(next).collect()
}

fn read(archive: &[u8]) -> Archive<'_> {
    let limits = Limits {
        max_entries: 1 << 20,
        max_name_len: 1 << 16,
        ..Limits::DEFAULT
    };
    let archive = Archive::open(archive, &limits).expect("an archive");
    assert_eq!(archive.warnings(), []);
    archive
}

/// **An archive is the records of 4.3.7, 4.3.12 and 4.3.16, field by field**, for a file
/// that is stored and one that is deflated.
#[test]
fn an_archive_is_the_records_of_the_specification() {
    let modified = Modified::new((2026, 2, 28), (13, 45, 59)).expect("a date");
    let options = EntryOptions {
        modified,
        attributes: Attributes {
            system: 3,
            external: 0o100_644 << 16,
        },
        ..EntryOptions::DEFLATED
    };
    let mut zip = Writer::new(Vec::new());
    zip.add("a", b"hello", &EntryOptions::STORED).expect("a");
    let data = text(1, 300);
    zip.add("d/\u{E9}", &data, &options).expect("b");
    let archive = zip.finish().expect("an archive");

    let mut expected: Vec<u8> = Vec::new();
    let fields = |out: &mut Vec<u8>, fields: &[(u64, usize)]| {
        for (value, width) in fields {
            out.extend_from_slice(&value.to_le_bytes()[..*width]);
        }
    };
    let first = u64::from(crc32(b"hello"));
    let second = u64::from(crc32(&data));
    let coded = deflate(&data);
    // 2026 is 46 years on, and 59 seconds are 29 of two.
    let (time, date) = ((13 << 11) | (45 << 5) | 29, (46 << 9) | (2 << 5) | 28);
    fields(
        &mut expected,
        &[
            (0x0403_4B50, 4),
            (10, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0x21, 2),
            (first, 4),
            (5, 4),
            (5, 4),
            (1, 2),
            (0, 2),
        ],
    );
    expected.extend_from_slice(b"ahello");
    let second_at = expected.len() as u64;
    fields(
        &mut expected,
        &[
            (0x0403_4B50, 4),
            (20, 2),
            (0x800, 2),
            (8, 2),
            (time, 2),
            (date, 2),
            (second, 4),
            (coded.len() as u64, 4),
            (300, 4),
            (4, 2),
            (0, 2),
        ],
    );
    expected.extend_from_slice("d/\u{E9}".as_bytes());
    expected.extend_from_slice(&coded);
    let directory = expected.len() as u64;
    fields(
        &mut expected,
        &[
            (0x0201_4B50, 4),
            (63, 2),
            (10, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0x21, 2),
            (first, 4),
            (5, 4),
            (5, 4),
            (1, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0, 4),
            (0, 4),
        ],
    );
    expected.extend_from_slice(b"a");
    fields(
        &mut expected,
        &[
            (0x0201_4B50, 4),
            (0x033F, 2),
            (20, 2),
            (0x800, 2),
            (8, 2),
            (time, 2),
            (date, 2),
            (second, 4),
            (coded.len() as u64, 4),
            (300, 4),
            (4, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0, 2),
            (0o100_644 << 16, 4),
            (second_at, 4),
        ],
    );
    expected.extend_from_slice("d/\u{E9}".as_bytes());
    let size = expected.len() as u64 - directory;
    fields(
        &mut expected,
        &[
            (0x0605_4B50, 4),
            (0, 2),
            (0, 2),
            (2, 2),
            (2, 2),
            (size, 4),
            (directory, 4),
            (0, 2),
        ],
    );
    assert_eq!(archive, expected);
}

/// One entry of the archives below: its name, its data, how it is kept, and in pieces of
/// what length its data comes, or whole where that is none.
type Case = (String, Vec<u8>, EntryOptions, Option<usize>);

fn cases() -> Vec<Case> {
    let levels = [DeflateLevel::Fast, DeflateLevel::Ratio, DeflateLevel::Dense];
    let deflated = |level: usize| EntryOptions {
        packing: Packing::Deflated(levels[level % 3]),
        ..EntryOptions::DEFLATED
    };
    let names = [
        "mimetype",
        "EPUB/a chapter.xhtml",
        "r\u{E9}sum\u{E9}.txt",
        "\u{645}\u{631}\u{62D}\u{628}\u{627}/\u{4F60}\u{597D}.png",
        "\u{1F600}",
        "../up and 100% #1?.bin",
        ".hidden",
    ];
    let mut cases = Vec::new();
    for (at, length) in [0usize, 1, 5, 300, 70_000, 200_000].into_iter().enumerate() {
        for (kind, piece) in [None, Some(1 << 20), Some(977)].into_iter().enumerate() {
            let number = cases.len();
            let name = |what: &str| format!("{number}/{what}/{}", names[number % names.len()]);
            let data = text(number, length);
            cases.push((name("d"), data.clone(), deflated(at + kind), piece));
            cases.push((name("s"), data, EntryOptions::STORED, piece));
            let noise = noise(number as u64, length);
            cases.push((name("n"), noise, deflated(at), piece));
        }
    }
    cases
}

fn write_all(cases: &[Case], zip64: Zip64, at_most: impl Fn(u64) -> Option<u64>) -> Vec<u8> {
    let mut zip = Writer::new(Vec::new()).with_zip64(zip64);
    for (name, data, options, piece) in cases {
        match piece {
            None => zip.add(name, data, options).expect("an entry"),
            Some(piece) => {
                let at_most = at_most(data.len() as u64);
                zip.begin(name, at_most, options).expect("an entry");
                for piece in data.chunks(*piece) {
                    zip.write(piece).expect("a piece");
                }
            }
        }
    }
    let written = zip.written();
    let archive = zip.finish().expect("an archive");
    assert!(written < archive.len() as u64);
    archive
}

/// **What is written is read back byte for byte by this crate's reader, with nothing to
/// warn of**: files that are there whole and files that come in pieces, stored and deflated,
/// with ZIP64's records where none is needed, where only a file that might grow has them,
/// and everywhere; by the directory, and by the headers alone where that is gone.
#[test]
fn what_is_written_is_read_back_byte_for_byte() {
    let cases = cases();
    let plain = write_all(&cases, Zip64::WhenNeeded, Some);
    let growing = write_all(&cases, Zip64::WhenNeeded, |_| None);
    let always = write_all(&cases, Zip64::Always, Some);
    let streamed = |(_, data, _, piece): &Case| piece.is_some() && !data.is_empty();
    for (what, archive) in [
        ("plain", &plain),
        ("growing", &growing),
        ("always", &always),
    ] {
        let mut read = read(archive);
        assert_eq!(read.route(), Route::CentralDirectory, "{what}");
        assert_eq!(read.entries().len(), cases.len(), "{what}");
        for (at, case) in cases.iter().enumerate() {
            let (name, data, options, _) = case;
            let entry = read.entries()[at].clone();
            assert_eq!(&entry.name, name, "{what}");
            assert_eq!(entry.streamed, streamed(case), "{what}: {name}");
            let deflated = options.packing != Packing::Stored && !data.is_empty();
            let method = [Method::Stored, Method::Deflated][usize::from(deflated)];
            assert_eq!(entry.method, method, "{what}: {name}");
            assert_eq!(entry.crc, Some(crc32(data)), "{what}: {name}");
            let zip64 = match what {
                "plain" => false,
                "growing" => streamed(case),
                _ => true,
            };
            let extra = if zip64 { 20 } else { 0 };
            assert_eq!(read.local_extra(at).map(<[u8]>::len), Some(extra), "{name}");
            let out = read.read(at).expect("the entry reads");
            assert!(out[..] == data[..], "{what}: {name}");
        }
        assert_eq!(read.warnings(), [], "{what}");
        let has_zip64 = le::rfind(archive, &ZIP64_EOCD_SIG).is_some();
        assert_eq!(has_zip64, what == "always");
    }
    assert!(plain.len() < growing.len() && growing.len() < always.len());

    // Without its directory an archive is what its headers say, which of a file that was
    // stored as it came is not how long it is.
    let found: Vec<Case> = cases
        .into_iter()
        .filter(|case| !streamed(case) || case.2.packing != Packing::Stored)
        .collect();
    for zip64 in [Zip64::WhenNeeded, Zip64::Always] {
        let archive = write_all(&found, zip64, |_| None);
        let end = le::find(&archive, 0, &CENTRAL_SIG).expect("a directory");
        let mut read = Archive::open(&archive[..end], &Limits::DEFAULT).expect("an archive");
        assert_eq!(read.route(), Route::LocalHeaderScan);
        assert_eq!(read.entries().len(), found.len());
        for (at, (name, data, ..)) in found.iter().enumerate() {
            assert_eq!(&read.entries()[at].name, name);
            assert!(
                read.read(at).expect("the entry reads")[..] == data[..],
                "{name}"
            );
        }
        assert!(!read.warnings().contains(&Warning::LocalHeaderDisagrees));
    }
}

/// How data is cut into pieces is nothing that an archive shows.
#[test]
fn the_pieces_data_comes_in_do_not_show() {
    let data = [text(3, 90_000), noise(4, 40_000)].concat();
    for options in [EntryOptions::STORED, EntryOptions::DEFLATED] {
        let whole = |pieces: &[&[u8]]| {
            let mut zip = Writer::new(Vec::new());
            zip.begin("a", None, &options).expect("an entry");
            for piece in pieces {
                zip.write(piece).expect("a piece");
            }
            zip.finish().expect("an archive")
        };
        let expected = whole(&[&data]);
        for piece in [1usize, 13, 4_096, 65_536] {
            let pieces: Vec<&[u8]> = data.chunks(piece).collect();
            assert!(whole(&pieces) == expected, "{piece}");
        }
        let (first, last) = data.split_at(70_001);
        assert!(whole(&[&[], first, &[], last, &[]]) == expected);
    }
}

/// **An archive of 65 535 entries or more ends in the records of ZIP64** (4.4.21), for a
/// count that fills the field of a plain one is what says to look there.
#[test]
fn an_archive_of_more_entries_than_the_plain_field_holds_has_zip64s_end() {
    for count in [65_534usize, 65_535, 65_540] {
        let mut zip = Writer::new(Vec::new());
        for at in 0..count {
            let name = format!("{at}");
            zip.add(&name, name.as_bytes(), &EntryOptions::STORED)
                .expect("an entry");
        }
        let archive = zip.finish().expect("an archive");
        let end = archive.len() - 22;
        let stated = le::u16le(&archive, end + 10);
        let is_zip64 = archive.get(end - 20..end - 16) == Some(&ZIP64_LOCATOR_SIG[..]);
        assert_eq!(is_zip64, count >= 65_535);
        assert_eq!(stated, u16::try_from(count.min(65_535)).ok());
        let mut read = read(&archive);
        assert_eq!(read.entries().len(), count);
        for at in [0, 1, count / 2, count - 1] {
            let data = read.read(at).expect("the entry reads");
            assert_eq!(data[..], *format!("{at}").as_bytes());
        }
    }
}

/// A sink that keeps the short writes, each with its place, and counts the long ones.
#[derive(Default)]
struct Counting {
    position: u64,
    kept: Vec<(u64, Vec<u8>)>,
}

/// The least length that is only counted.
const LONG: usize = 1 << 20;

impl Write for Counting {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() < LONG {
            self.kept.push((self.position, bytes.to_vec()));
        }
        self.position += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Counting {
    /// What was written at a place.
    fn at(&self, position: u64) -> &[u8] {
        let kept = self.kept.iter().find(|(at, _)| *at == position);
        &kept.expect("something short is there").1
    }
}

/// The entries of a directory of `count` records, and how long it is.
fn directory(bytes: &[u8], count: usize) -> (Vec<Entry>, usize) {
    let (mut entries, mut at) = (Vec::new(), 0);
    let mut warnings = crate::Warnings::default();
    for index in 0..count {
        let record = dir::parse_central(bytes, at, index, &Limits::DEFAULT, &mut warnings);
        let (entry, next) = record.expect("a record");
        entries.push(entry);
        at = next;
    }
    (entries, at)
}

/// **Sizes and places past 4 GiB are in the records of ZIP64**, and those below it are not:
/// an entry as long as that goes to a sink that counts it, and what the directory says of it
/// and of the one after it is what went there.
#[test]
fn sizes_and_places_past_4_gib_are_in_zip64s_records() {
    const GIB: u64 = 1 << 30;
    let piece = vec![0u8; LONG];
    let mut zip = Writer::new(Counting::default());
    let long = Precoded {
        method: 8,
        crc: 0x1234_5678,
        uncompressed_size: 5 * GIB + 7,
        coding_flags: 0,
    };
    zip.begin_precoded("long", None, &long, &EntryOptions::DEFLATED)
        .expect("an entry");
    for _ in 0..4 * GIB / LONG as u64 {
        zip.write(&piece).expect("a piece");
    }
    zip.write(b"abc").expect("a piece");
    zip.add("after", b"it", &EntryOptions::STORED)
        .expect("an entry");
    let expands = Precoded {
        uncompressed_size: 4 * GIB,
        ..long
    };
    zip.add_precoded("expands", b"xyz", &expands, &EntryOptions::DEFLATED)
        .expect("an entry");
    zip.begin("last", Some(9), &EntryOptions::STORED)
        .expect("an entry");
    zip.write(b"the last").expect("a piece");
    zip.end().expect("the end of it");
    let start = zip.written();
    let sink = zip.finish().expect("an archive");

    // The first header says that the sizes are to come, in ZIP64's extra field, and the
    // descriptor has them in eight bytes each.
    let header = crate::local::parse_local(sink.at(0), 0).expect("a header");
    assert!(header.zip64 && header.flags & FLAG_STREAMED != 0);
    assert_eq!((header.compressed_size, header.uncompressed_size), (0, 0));
    let first = (header.data_offset as u64, 4 * GIB + 3);
    let descriptor = sink.at(first.0 + first.1);
    let read = crate::local::parse_descriptor(descriptor, 0, first.1, true);
    let read = read.expect("a descriptor");
    assert_eq!(
        (
            read.crc,
            read.compressed_size,
            read.uncompressed_size,
            read.end
        ),
        (long.crc, first.1, long.uncompressed_size, 24)
    );

    let (entries, length) = directory(sink.at(start), 4);
    let sizes: Vec<(&str, u64, u64)> = entries
        .iter()
        .map(|e| (&*e.name, e.compressed_size, e.uncompressed_size))
        .collect();
    assert_eq!(
        sizes,
        [
            ("long", first.1, long.uncompressed_size),
            ("after", 2, 2),
            ("expands", 3, 4 * GIB),
            ("last", 8, 8),
        ]
    );
    let after = first.0 + first.1 + 24;
    let expands = after + 30 + 5 + 2;
    let last = expands + 30 + 7 + 20 + 3;
    let places: Vec<u64> = entries.iter().map(|entry| entry.header_offset).collect();
    assert_eq!(places, [0, after, expands, last]);
    assert_eq!(start, last + 30 + 4 + 8 + 16);
    for (place, name) in [(after, "after"), (expands, "expands"), (last, "last")] {
        let header = crate::local::parse_local(sink.at(place), 0).expect("a header");
        assert_eq!(header.name, name.as_bytes());
        assert_eq!(header.zip64, name == "expands");
    }

    let end = sink.at(start + length as u64);
    assert_eq!(end[..4], ZIP64_EOCD_SIG);
    let numbers = [24, 32, 40, 48].map(|at| le::u64le(end, at));
    assert_eq!(
        numbers,
        [Some(4), Some(4), Some(length as u64), Some(start)]
    );
    assert_eq!(end[56..60], ZIP64_LOCATOR_SIG);
    assert_eq!(le::u64le(end, 64), Some(start + length as u64));
    assert_eq!(end[76..80], EOCD_SIG);
    // The count and the directory's length have room, and its place has not.
    let fields = (le::u16le(end, 86), le::u32le(end, 88), le::u32le(end, 92));
    assert_eq!(
        fields,
        (Some(4), u32::try_from(length).ok(), Some(u32::MAX))
    );
    assert_eq!(end.len(), 98);
}

/// The last size that a plain field holds is one less than what says to look elsewhere.
#[test]
fn a_size_has_a_plain_field_as_long_as_that_can_say_it() {
    for (size, wide) in [
        (u64::from(u32::MAX) - 1, false),
        (u64::from(u32::MAX), true),
    ] {
        let mut zip = Writer::new(Vec::new());
        let precoded = Precoded {
            method: 8,
            crc: 1,
            uncompressed_size: size,
            coding_flags: 0,
        };
        zip.add_precoded("a", b"b", &precoded, &EntryOptions::DEFLATED)
            .expect("an entry");
        let archive = zip.finish().expect("an archive");
        let read = read(&archive);
        assert_eq!(read.entries()[0].uncompressed_size, size);
        assert_eq!(read.local_extra(0).map(<[u8]>::is_empty), Some(!wide));
        assert_eq!(
            archive.len(),
            30 + 2 + 46 + 1 + 22 + if wide { 20 + 12 } else { 0 }
        );
    }
}

/// An entry that is longer than it was to be ends the archive, and one that is as long as it
/// was to be does not.
#[test]
fn an_entry_is_held_to_the_length_that_was_said() {
    let mut zip = Writer::new(Vec::new());
    zip.begin("a", Some(4), &EntryOptions::STORED)
        .expect("an entry");
    zip.write(b"four").expect("four bytes");
    zip.begin("b", Some(4), &EntryOptions::STORED)
        .expect("an entry");
    zip.write(b"fo").expect("two bytes");
    assert!(matches!(
        zip.write(b"ur."),
        Err(WriteError::TooLong { at_most: 4 })
    ));
    assert!(matches!(zip.end(), Err(WriteError::Ended)));
    assert!(matches!(zip.finish(), Err(WriteError::Ended)));
}

/// A name that no entry can have is refused, and the archive goes on without it.
#[test]
fn a_name_that_is_none_is_refused_and_the_archive_goes_on() {
    let mut zip = Writer::new(Vec::new());
    let longest = "n".repeat(LONGEST_NAME - 1);
    let too_long = "n".repeat(LONGEST_NAME);
    zip.add(&longest, b"", &EntryOptions::STORED)
        .expect("an entry");
    zip.add("a", b"1", &EntryOptions::STORED).expect("an entry");
    for (name, fault) in [
        ("", NameFault::Empty),
        (&*too_long, NameFault::TooLong),
        ("/a", NameFault::Absolute),
        ("C:/a", NameFault::Absolute),
        ("c:", NameFault::Absolute),
        ("a\\b", NameFault::Backslash),
        ("a/", NameFault::Directory),
        ("a", NameFault::Taken),
    ] {
        let refused = |result: Result<(), WriteError>| match result {
            Err(WriteError::Name(found)) => assert_eq!(found, fault, "{name}"),
            other => panic!("{name}: {other:?}"),
        };
        refused(zip.add(name, b"x", &EntryOptions::STORED));
        refused(zip.begin(name, None, &EntryOptions::STORED));
        assert!(
            matches!(zip.write(b"x"), Err(WriteError::NoEntry)),
            "{name}"
        );
    }
    zip.add("A", b"2", &EntryOptions::STORED).expect("an entry");
    let archive = zip.finish().expect("an archive");
    let names: Vec<usize> = read(&archive)
        .entries()
        .iter()
        .map(|e| e.name.len())
        .collect();
    assert_eq!(names, [LONGEST_NAME - 1, 1, 1]);
}

/// A directory is an entry with no data, its name ending in the slash that makes it one, and
/// so is what is said of it (4.4.15, 4.4.17.1).
#[test]
fn a_directory_is_an_entry_with_a_slash_and_no_data() {
    let mut zip = Writer::new(Vec::new());
    zip.add_directory("images", &EntryOptions::DEFLATED)
        .expect("one");
    zip.add_directory("images/deep/", &EntryOptions::STORED)
        .expect("one");
    let unix = EntryOptions {
        attributes: Attributes {
            system: 3,
            external: 0o40_755 << 16,
        },
        ..EntryOptions::STORED
    };
    zip.add_directory("u", &unix).expect("one");
    assert!(matches!(
        zip.add_directory("images/", &EntryOptions::STORED),
        Err(WriteError::Name(NameFault::Taken))
    ));
    assert!(matches!(
        zip.add_directory("/", &EntryOptions::STORED),
        Err(WriteError::Name(NameFault::Empty))
    ));
    let archive = zip.finish().expect("an archive");
    let mut read = read(&archive);
    let names: Vec<&str> = read.entries().iter().map(|e| &*e.name).collect();
    assert_eq!(names, ["images/", "images/deep/", "u/"]);
    assert!(read.entries().iter().all(Entry::is_directory));
    assert!(read.read(0).expect("it reads").is_empty());
    let mut at = le::find(&archive, 0, &CENTRAL_SIG).expect("a directory");
    let mut attributes = Vec::new();
    for entry in read.entries() {
        attributes.push((archive[at + 5], le::u32le(&archive, at + 38)));
        at += 46 + entry.name.len();
    }
    assert_eq!(
        attributes,
        [(0, Some(0x10)), (0, Some(0x10)), (3, Some(0o40_755 << 16))]
    );
}

/// An entry of another archive is put in one as it is, coded by whatever it is coded by.
#[test]
fn an_entry_that_is_coded_already_is_put_in_as_it_is() {
    let data = text(9, 5_000);
    let coded = deflate(&data);
    let deflated = Precoded {
        method: 8,
        crc: crc32(&data),
        uncompressed_size: 5_000,
        coding_flags: 0,
    };
    // An LZMA stream that ends in a marker says so, and says nothing of anything else.
    let elsewhere = Precoded {
        method: crate::LZMA,
        coding_flags: 0b10,
        ..deflated
    };
    let claims_more = Precoded {
        coding_flags: u16::MAX,
        ..elsewhere
    };
    let mut zip = Writer::new(Vec::new());
    zip.add_precoded("a", &coded, &deflated, &EntryOptions::STORED)
        .expect("an entry");
    zip.begin_precoded("b", Some(9_000), &deflated, &EntryOptions::STORED)
        .expect("an entry");
    for piece in coded.chunks(100) {
        zip.write(piece).expect("a piece");
    }
    zip.add_precoded("c", b"lzma", &elsewhere, &EntryOptions::STORED)
        .expect("an entry");
    zip.begin_precoded("d", None, &NOTHING, &EntryOptions::STORED)
        .expect("an entry");
    zip.add_precoded("e", b"lzma", &claims_more, &EntryOptions::STORED)
        .expect("an entry");
    let archive = zip.finish().expect("an archive");
    let mut read = read(&archive);
    let flags = |at: usize| {
        let header = usize::try_from(read.entries()[at].header_offset).ok()?;
        le::u16le(&archive, header + 6)
    };
    let flags = [0, 1, 2, 3, 4].map(flags);
    assert_eq!(
        flags,
        [Some(0), Some(FLAG_STREAMED), Some(2), Some(0), Some(6)]
    );
    for at in 0..2 {
        assert_eq!(read.entries()[at].method, Method::Deflated);
        assert!(read.read(at).expect("it reads")[..] == data[..]);
    }
    assert_eq!(read.entries()[2].method, Method::Other(14));
    assert!(read.read(3).expect("it reads").is_empty());
    assert_eq!(read.warnings(), []);
}

/// A sink that takes so many bytes and then no more.
struct Full(usize);

impl Write for Full {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::Error::other("full"));
        }
        let taken = bytes.len().min(self.0);
        self.0 -= taken;
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// **The first error of the sink is given back and nothing is written after it**, wherever it
/// comes: an archive that a record is missing from is not gone on with.
#[test]
fn an_error_of_the_sink_ends_the_archive() {
    let write = |room: usize| -> Result<(), WriteError> {
        let mut zip = Writer::new(Full(room));
        zip.add("a", b"stored", &EntryOptions::STORED)?;
        zip.begin("b", None, &EntryOptions::DEFLATED)?;
        zip.write(b"deflated")?;
        zip.add_directory("c", &EntryOptions::STORED)?;
        zip.finish().map(|_| ())
    };
    let enough = (0..1_000)
        .find(|room| write(*room).is_ok())
        .expect("some room is enough");
    assert!(enough > 200);
    for room in 0..enough {
        assert!(matches!(write(room), Err(WriteError::Sink(_))), "{room}");
    }
    let mut zip = Writer::new(Full(10));
    let first = zip.add("a", b"stored", &EntryOptions::STORED);
    assert!(matches!(first, Err(WriteError::Sink(_))));
    let after = zip.add("b", b"", &EntryOptions::STORED);
    assert!(matches!(after, Err(WriteError::Ended)));
    assert!(matches!(zip.write(b"x"), Err(WriteError::Ended)));
    assert!(matches!(zip.finish(), Err(WriteError::Ended)));
}

/// A date is one that there is, and one that MS-DOS has (4.4.6).
#[test]
fn a_date_is_one_that_a_calendar_and_a_zip_have() {
    let midnight = (0, 0, 0);
    assert_eq!(Modified::new((1980, 1, 1), midnight), Some(Modified::FIRST));
    let last = Modified::new((2107, 12, 31), (23, 59, 59)).expect("the last there is");
    assert_eq!((last.date, last.time), (0xFF9F, 0xBF7D));
    for day in [(2000, 2, 29), (2024, 2, 29), (2023, 2, 28), (2023, 4, 30)] {
        assert!(Modified::new(day, midnight).is_some(), "{day:?}");
    }
    for day in [
        (1979, 12, 31),
        (2108, 1, 1),
        (2100, 2, 29),
        (2023, 2, 29),
        (2023, 4, 31),
        (2023, 0, 1),
        (2023, 13, 1),
        (2023, 1, 0),
        (2023, 1, 32),
    ] {
        assert_eq!(Modified::new(day, midnight), None, "{day:?}");
    }
    for time in [(24, 0, 0), (0, 60, 0), (0, 0, 60)] {
        assert_eq!(Modified::new((2023, 1, 1), time), None, "{time:?}");
    }
}
