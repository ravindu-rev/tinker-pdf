//! The files of Mobipocket's family read into their records, their headers and their
//! text: `tinker_pdf::mobi`.
//!
//! The files are built here from the format's published descriptions, the MobileRead
//! wiki's pages on PDB, PalmDOC and MOBI, field by field; so what each decodes to is what
//! those state, and a file that is not as they have it is refused by the reason that is
//! there for it.

#![cfg(feature = "mobi")]

use tinker_pdf::mobi::{MobiBook, MobiError, PalmDatabase, TextCompression, TextEncoding};
use tinker_pdf::{Document, OpenError};

/// A database of `records`: the header's 78 bytes, eight for each record, two that are
/// nothing's, and the records.
fn database(name: &str, kind: &[u8; 8], records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 32];
    out[..name.len()].copy_from_slice(name.as_bytes());
    out.extend_from_slice(&0x0008_u16.to_be_bytes()); // attributes: back it up
    out.extend_from_slice(&7_u16.to_be_bytes()); // version
    out.extend_from_slice(&3_000_000_000_u32.to_be_bytes()); // made, from 1904
    out.extend_from_slice(&1_000_000_000_u32.to_be_bytes()); // changed, from 1970
    out.extend_from_slice(&0_u32.to_be_bytes()); // never backed up
    out.extend_from_slice(&[0; 12]); // its modification number, and where its two areas are
    out.extend_from_slice(kind);
    out.extend_from_slice(&[0; 8]); // its seed, and what only a device uses
    out.extend_from_slice(&(records.len() as u16).to_be_bytes());
    let mut at = out.len() + 8 * records.len() + 2;
    for (number, record) in records.iter().enumerate() {
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.push(0x40 | 3); // changed, and in the third category
        out.extend_from_slice(&(2 * number as u32).to_be_bytes()[1..]);
        at += record.len();
    }
    out.extend_from_slice(&[0; 2]);
    records
        .iter()
        .for_each(|record| out.extend_from_slice(record));
    out
}

/// The first sixteen bytes of a book's first record.
fn text_header(compression: u16, length: usize, records: usize, encryption: u16) -> Vec<u8> {
    let mut out = compression.to_be_bytes().to_vec();
    out.extend_from_slice(&[0; 2]);
    out.extend_from_slice(&(length as u32).to_be_bytes());
    out.extend_from_slice(&(records as u16).to_be_bytes());
    out.extend_from_slice(&4096_u16.to_be_bytes());
    out.extend_from_slice(&encryption.to_be_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

/// A first record whose `MOBI` header is `length` bytes long and has these numbers at
/// these offsets of the record, and none anywhere else, with `behind` behind it.
fn first_record(text: Vec<u8>, length: usize, fields: &[(usize, u32)], behind: &[u8]) -> Vec<u8> {
    let mut out = text;
    out.resize(16 + length, 0xFF);
    out[16..20].copy_from_slice(b"MOBI");
    out[20..24].copy_from_slice(&(length as u32).to_be_bytes());
    for &(at, number) in fields {
        out[at..at + 4].copy_from_slice(&number.to_be_bytes());
    }
    out.extend_from_slice(behind);
    out
}

/// The header of metadata, with its records and what fills it up to a multiple of four.
fn metadata(records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut data = Vec::new();
    for (kind, said) in records {
        data.extend_from_slice(&kind.to_be_bytes());
        data.extend_from_slice(&(said.len() as u32 + 8).to_be_bytes());
        data.extend_from_slice(said);
    }
    let mut out = b"EXTH".to_vec();
    out.extend_from_slice(&(data.len() as u32 + 12).to_be_bytes());
    out.extend_from_slice(&(records.len() as u32).to_be_bytes());
    out.extend_from_slice(&data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// What a book of version 6 has in its header that is not nothing.
const VERSION_6: [(usize, u32); 14] = [
    (24, 2),      // a book of Mobipocket's
    (28, 65_001), // in UTF-8
    (32, 77),     // the number that is its own
    (36, 6),      // of version 6
    (80, 3),      // the first record that is no text
    (84, 0),      // where its name is, and
    (88, 0),      // how long, which each test says
    (92, 2_057),  // in British English
    (104, 6),     // for a reader of version 6
    (108, 4),     // the first picture
    (112, u32::MAX),
    (116, 0),
    (128, 0), // no metadata
    (240, 0), // nothing behind the text
];

/// [`VERSION_6`] with other numbers in it.
fn with(changed: &[(usize, u32)]) -> Vec<(usize, u32)> {
    let mut fields = VERSION_6.to_vec();
    fields.extend_from_slice(changed);
    fields
}

/// The number that an entry behind a text ends in, and is as long as: seven bits to a
/// byte, the first with its highest bit set.
fn backward(number: usize) -> Vec<u8> {
    let mut out = vec![(number & 0x7F) as u8];
    let mut rest = number >> 7;
    while rest > 0 {
        out.insert(0, (rest & 0x7F) as u8);
        rest >>= 7;
    }
    out[0] |= 0x80;
    out
}

fn book(records: &[Vec<u8>]) -> MobiBook {
    MobiBook::read(database("A Book", b"BOOKMOBI", records)).expect("a book")
}

/// **The container is as the description has it**: its header's fields, where each record
/// is and what the list says of it, and its times, by which of their two beginnings each
/// counts from.
#[test]
fn a_database_is_its_header_and_its_records() {
    let records = [b"first".to_vec(), Vec::new(), b"third".to_vec()];
    let mut file = database("Cafe", b"DataPlkr", &records);
    file[3] = 0xE9;
    let read = PalmDatabase::read(file).expect("a database");
    assert_eq!(read.name, "Caf\u{E9}");
    assert_eq!((read.attributes, read.version), (8, 7));
    assert_eq!((&read.kind, &read.creator), (b"Data", b"Plkr"));
    // 3 000 000 000 seconds after 1904 are 917 155 200 after 1970, in January of 1999.
    assert_eq!(read.created, Some(917_155_200));
    assert_eq!((read.modified, read.backed_up), (Some(1_000_000_000), None));
    let list = read.records.iter().map(|r| (r.attributes, r.unique_id));
    let list: Vec<_> = list.collect();
    assert_eq!(list, [(0x43, 0), (0x43, 2), (0x43, 4)]);
    assert_eq!(read.records[0].range, 78 + 24 + 2..78 + 24 + 7);
    for (number, record) in records.iter().enumerate() {
        assert_eq!(read.record(number).as_ref(), Some(record), "{number}");
    }
    assert_eq!(read.record(3), None);
    // Without a record, and with a name that fills its field.
    let empty = PalmDatabase::read(database(&"n".repeat(32), b"appltest", &[]));
    let empty = empty.expect("a database");
    assert_eq!((empty.name.len(), empty.records.len()), (32, 0));
}

/// A database whose list is cut off or lies about its records is refused, by which of
/// them it is.
#[test]
fn a_database_that_is_malformed_says_where() {
    let whole = database("a", b"BOOKMOBI", &[b"one".to_vec(), b"two".to_vec()]);
    for end in 0..78 + 16 {
        let read = PalmDatabase::read(&whole[..end]);
        assert_eq!(read, Err(MobiError::Truncated), "cut at {end}");
    }
    // Cut inside the records, the last is as long as it is.
    let cut = PalmDatabase::read(&whole[..whole.len() - 1]).expect("a database");
    assert_eq!(cut.record(1), Some(b"tw".to_vec()));
    let begins = |number: usize, at: u32| {
        let mut file = whole.clone();
        file[78 + 8 * number..][..4].copy_from_slice(&at.to_be_bytes());
        PalmDatabase::read(file)
    };
    let length = whole.len() as u32;
    assert_eq!(
        begins(0, 93),
        Err(MobiError::RecordOutOfPlace(0)),
        "in the list"
    );
    assert!(begins(0, 94).is_ok(), "with nothing in front of it");
    assert_eq!(
        begins(1, 95),
        Err(MobiError::RecordOutOfPlace(1)),
        "before the first"
    );
    assert!(begins(1, length).is_ok(), "empty, at the end");
    assert_eq!(begins(1, length + 1), Err(MobiError::RecordOutOfPlace(1)));
    assert_eq!(begins(1, u32::MAX), Err(MobiError::RecordOutOfPlace(1)));
}

/// Each code of the compression, by the description's list, and what runs past an end.
#[test]
fn a_compressed_record_decodes_as_the_description_states() {
    let read = |record: &[u8]| {
        let first = text_header(2, 0, 1, 0);
        MobiBook::read(database("a", b"TEXtREAd", &[first, record.to_vec()]))
            .expect("a book")
            .text_record(0)
    };
    // How far back, and how many.
    let pair = |distance: u16, length: u16| (0x8000 | distance << 3 | (length - 3)).to_be_bytes();
    let malformed = Err(MobiError::TextMalformed(0));
    for (record, expected) in [
        (vec![], b"".to_vec()),
        (vec![0x00, 0x09, b' ', b'a', 0x7F], b"\0\x09 a\x7F".to_vec()),
        // Literals: from one to eight of any byte.
        (
            vec![0x01, 0xFF, 0x03, 0x80, 0x01, 0xC1],
            b"\xFF\x80\x01\xC1".to_vec(),
        ),
        (
            b"\x08\x81\x82\x83\x84\x85\x86\x87\x88".to_vec(),
            b"\x81\x82\x83\x84\x85\x86\x87\x88".to_vec(),
        ),
        // A space, and a letter with its highest bit off.
        (vec![0xC0, 0xE1, 0xFF], b" @ a \x7F".to_vec()),
        ([b"abcdef", &pair(6, 3)[..]].concat(), b"abcdefabc".to_vec()),
        (
            [b"abcdefghijkl", &pair(11, 10)[..]].concat(),
            b"abcdefghijklbcdefghijk".to_vec(),
        ),
        // A pair that copies what it writes.
        (
            [b"ab", &pair(1, 4)[..], &pair(2, 3)[..]].concat(),
            b"abbbbbbbb".to_vec(),
        ),
        (
            [vec![b'x'; 2_047], pair(2_047, 3).to_vec()].concat(),
            vec![b'x'; 2_050],
        ),
    ] {
        assert_eq!(read(&record), Ok(expected), "{record:02X?}");
    }
    for record in [
        vec![0x01],
        vec![0x08, 1, 2, 3, 4, 5, 6, 7],
        vec![b'a', 0x80],
        vec![b'a', 0xBF],
        pair(1, 3).to_vec(),
        [b"a", &pair(0, 3)[..]].concat(),
        [b"a", &pair(2, 3)[..]].concat(),
    ] {
        assert_eq!(read(&record), malformed, "{record:02X?}");
    }
}

/// A PalmDOC is a book without a name of its own or a header: its text, in records that
/// are compressed or are not, is all it has.
#[test]
fn a_palmdoc_is_its_text() {
    let (one, two) = (b"One line.\nAnd \xE9".to_vec(), b"another.\n".to_vec());
    for (kind, compression) in [(b"TEXtREAd", 1), (b"TEXtTlDc", 1), (b"TEXtREAd", 2)] {
        let first = text_header(compression, one.len() + two.len(), 2, 0);
        let mut text = [one.clone(), two.clone()];
        if compression == 2 {
            // The space and the letter behind it in one byte, and one past ASCII as itself.
            text[0] = b"One\xECine.\nAnd \x01\xE9".to_vec();
        }
        let records = [
            first,
            text[0].clone(),
            text[1].clone(),
            b"a bookmark".to_vec(),
        ];
        let read = MobiBook::read(database("A Text", kind, &records)).expect("a book");
        assert_eq!(read.header.text_length as usize, one.len() + two.len());
        assert_eq!(
            (read.header.text_records, read.header.record_size),
            (2, 4096)
        );
        let expected = if compression == 1 {
            TextCompression::Stored
        } else {
            TextCompression::PalmDoc
        };
        assert_eq!(read.header.compression, expected);
        assert_eq!(read.text(), Ok([one.clone(), two.clone()].concat()));
        assert_eq!(read.text_record(1), Ok(two.clone()));
        assert_eq!(read.text_record(2), Err(MobiError::NoSuchRecord(2)));
        assert_eq!(read.mobi, None);
        assert_eq!(read.title().as_deref(), Ok("A Text"));
        assert_eq!(read.metadata(), Ok(vec![]));
        assert_eq!(read.encoding(), Ok(TextEncoding::Windows1252));
    }
    // Where its reader had got to stands where a book's encryption does.
    let first = [&text_header(1, 3, 1, 0)[..12], &[0, 9, 0, 0]].concat();
    let read = MobiBook::read(database("a", b"TEXtREAd", &[first, b"abc".to_vec()]));
    assert_eq!(read.expect("a book").text(), Ok(b"abc".to_vec()));
}

/// A book is read here and is not a document: to [`Document::open`] there is none in it.
#[test]
fn a_book_opens_as_no_document() {
    let text = b"So it began.".to_vec();
    let first = text_header(1, text.len(), 1, 0);
    for kind in [b"TEXtREAd", b"BOOKMOBI"] {
        let file = database("Book", kind, &[first.clone(), text.clone()]);
        let book = MobiBook::read(file.clone()).expect("a book");
        assert_eq!(book.text(), Ok(text.clone()));
        let refused = Document::open(file).map(|document| document.page_count());
        assert_eq!(refused, Err(OpenError::NotAPdf));
    }
}

/// **The headers are what their fields say**: what kind of book it is, in which encoding
/// and language, where its records are, its name, whole, and its metadata.
#[test]
fn a_books_headers_are_their_fields() {
    let title = "Alice\u{2019}s Adventures in Wonderland, by Lewis Carroll";
    let said: [(u32, &[u8]); 5] = [
        (100, b"Lewis Carroll"),
        (105, b"Fantasy"),
        (105, "Tr\u{E4}ume".as_bytes()),
        (201, &[0, 0, 0, 1]),
        (117, b""),
    ];
    let behind = metadata(&said);
    let name_at = 16 + 232 + behind.len() + 4;
    let behind = [&behind[..], b"\0\0\0\0", title.as_bytes(), b"\0\0"].concat();
    let fields = with(&[(84, name_at as u32), (88, title.len() as u32), (128, 0x50)]);
    let first = first_record(text_header(1, 4, 1, 0), 232, &fields, &behind);
    let read = book(&[first, b"text".to_vec()]);
    let mobi = read.mobi.as_ref().expect("a header");
    assert_eq!(
        (mobi.kind, mobi.encoding, mobi.unique_id, mobi.version),
        (2, 65_001, 77, 6)
    );
    assert_eq!((mobi.first_non_text, mobi.first_image), (Some(3), Some(4)));
    assert_eq!((mobi.locale, mobi.minimum_version), (Some(2_057), Some(6)));
    assert_eq!((mobi.first_huffman, mobi.huffman_records), (None, Some(0)));
    assert_eq!((mobi.contents_index, mobi.trailers), (None, 0));
    // Any other field by its place in the descriptions, inside the header.
    assert_eq!(
        (mobi.word(16), mobi.word(20)),
        (Some(u32::from_be_bytes(*b"MOBI")), Some(232))
    );
    assert_eq!(
        (mobi.word(40), mobi.word(244)),
        (Some(u32::MAX), Some(u32::MAX))
    );
    assert_eq!(
        (mobi.word(12), mobi.word(245), mobi.word(usize::MAX)),
        (None, None, None)
    );

    assert_eq!(read.encoding(), Ok(TextEncoding::Utf8));
    assert_eq!(read.title().as_deref(), Ok(title));
    assert_eq!(read.database.name, "A Book");
    let stated = read.metadata().expect("metadata");
    let stated: Vec<_> = stated
        .iter()
        .map(|r| (r.kind, r.data.as_slice(), r.number()))
        .collect();
    let expected = said.map(|(kind, data)| (kind, data, (kind == 201).then_some(1)));
    assert_eq!(stated, expected);
    assert_eq!(TextEncoding::Utf8.decode(said[2].1), "Tr\u{E4}ume");
    assert_eq!(
        TextEncoding::Windows1252.decode(b"\x93a\x94"),
        "\u{201C}a\u{201D}"
    );

    // A header of an older version is shorter, and has less: no name, and nothing that
    // says what is behind the text.
    let short = first_record(text_header(1, 4, 1, 0), 24, &VERSION_6[..4], b"");
    let read = book(&[short, b"text".to_vec()]);
    let mobi = read.mobi.as_ref().expect("a header");
    assert_eq!(
        (mobi.version, mobi.first_image, mobi.locale, mobi.trailers),
        (6, None, None, 0)
    );
    assert_eq!(read.title().as_deref(), Ok("A Book"));
    assert_eq!(read.metadata(), Ok(vec![]));
    assert_eq!(read.text(), Ok(b"text".to_vec()));
    // One of Mobipocket's without the header is as a PalmDOC is.
    let bare = book(&[text_header(1, 4, 1, 0), b"text".to_vec()]);
    assert_eq!(
        (bare.mobi.is_none(), bare.text()),
        (true, Ok(b"text".to_vec()))
    );
}

/// **What stands behind the text of a record is no text of it**: an entry to each bit,
/// the longer ones by the number they end in, and the rest of a character that is cut in
/// two, with which the next record begins again.
#[test]
fn what_stands_behind_a_text_is_left_out() {
    let of = |trailers: u32, records: &[Vec<u8>]| {
        let fields = with(&[(240, trailers)]);
        let first = first_record(text_header(1, 0, records.len(), 0), 228, &fields, b"");
        book(&[&[first], records].concat())
    };
    let entry = |data: usize| {
        // The number has itself in what it counts.
        let size = data + 1 + usize::from(data + 1 > 0x7F);
        [vec![0xAA; data], backward(size)].concat()
    };
    let character = "\u{20AC}".as_bytes();
    // The first is one byte of three, and two of them behind it; the next begins with all.
    let cut = [&b"3 "[..], &character[..1], &character[1..], &[2 | 0x80]].concat();
    let whole = [character, b" each", &[0][..]].concat();
    let read = of(1, &[cut.clone(), whole.clone()]);
    assert_eq!(read.text_record(0), Ok([b"3 ", &character[..1]].concat()));
    assert_eq!(read.text_record(1), Ok([character, b" each"].concat()));

    for data in [0, 1, 125, 126, 127, 300] {
        let read = of(2, &[[&b"text"[..], &entry(data)].concat()]);
        assert_eq!(read.text(), Ok(b"text".to_vec()), "{data}");
    }
    // One of each, that of the lowest bit first.
    let all = [
        &b"a"[..],
        &[0x82, 0xAC, 2],
        &entry(200),
        &entry(3),
        &entry(0),
    ]
    .concat();
    assert_eq!(of(0b1_0111, &[all]).text(), Ok(b"a".to_vec()));
    // Bits of a header of an earlier version say nothing.
    let mut fields = with(&[(240, 2), (36, 4)]);
    let first = first_record(text_header(1, 0, 1, 0), 228, &fields, b"");
    assert_eq!(
        book(&[first, b"text".to_vec()]).text(),
        Ok(b"text".to_vec())
    );
    fields = with(&[(240, 2)]);
    let first = first_record(text_header(1, 0, 1, 0), 224, &fields[..13], b"");
    assert_eq!(
        book(&[first, b"text".to_vec()]).text(),
        Ok(b"text".to_vec())
    );

    let malformed = Err(MobiError::TrailerMalformed(1));
    for (trailers, record) in [
        (1, vec![]),
        (1, vec![b'a', 3]),
        (2, vec![]),
        (2, vec![0x80]),
        (2, [&b"a"[..], &backward(3)].concat()),
        (2, vec![1, 1, 1, 1, 1, 1]),
        (6, [&b"a"[..], &entry(2)].concat()),
    ] {
        let read = of(trailers, &[entry(9), record.clone()]);
        assert_eq!(read.text_record(1), malformed, "{trailers}, {record:02X?}");
    }
}

/// What is not a book, or not one whose text can be read, is refused by its name, and
/// what of it can be read still is.
#[test]
fn what_cannot_be_read_says_why() {
    let read = |kind: &[u8; 8], records: &[Vec<u8>]| MobiBook::read(database("a", kind, records));
    let text = || text_header(1, 4, 1, 0);
    let one = || b"text".to_vec();
    assert_eq!(
        read(b"DataPlkr", &[text(), one()]).err(),
        Some(MobiError::NotABook)
    );
    assert_eq!(
        read(b"TEXtMOBI", &[text(), one()]).err(),
        Some(MobiError::NotABook)
    );
    assert_eq!(
        read(b"BOOKMOBI", &[]).err(),
        Some(MobiError::NoSuchRecord(0))
    );
    assert_eq!(
        read(b"BOOKMOBI", &[text()]).err(),
        Some(MobiError::TooFewRecords)
    );
    for end in 0..16 {
        let cut = read(b"TEXtREAd", &[text()[..end].to_vec(), one()]);
        assert_eq!(cut.err(), Some(MobiError::HeaderCut), "cut at {end}");
    }
    let unknown = read(b"BOOKMOBI", &[text_header(3, 4, 1, 0), one()]);
    assert_eq!(unknown.err(), Some(MobiError::UnknownCompression(3)));

    // A header that ends before its fields do, or outside the record.
    let whole = first_record(text(), 232, &VERSION_6, b"");
    for end in 20..whole.len() {
        let cut = read(b"BOOKMOBI", &[whole[..end].to_vec(), one()]);
        assert_eq!(cut.err(), Some(MobiError::HeaderCut), "cut at {end}");
    }
    let brief = first_record(text(), 23, &VERSION_6[..3], b"behind it");
    assert_eq!(
        read(b"BOOKMOBI", &[brief, one()]).err(),
        Some(MobiError::HeaderCut)
    );

    let of = |header: Vec<u8>, fields: &[(usize, u32)], behind: &[u8]| {
        book(&[first_record(header, 232, &with(fields), behind), one()])
    };
    let huffman = of(text_header(17_480, 4, 1, 0), &[(112, 5), (116, 3)], b"");
    assert_eq!(huffman.header.compression, TextCompression::Huffman);
    let mobi = huffman.mobi.as_ref().expect("a header");
    assert_eq!(
        (mobi.first_huffman, mobi.huffman_records),
        (Some(5), Some(3))
    );
    assert_eq!(huffman.text(), Err(MobiError::HuffmanCompressed));
    let locked = of(text_header(1, 4, 1, 2), &[], b"");
    assert_eq!(locked.text(), Err(MobiError::Encrypted(2)));
    let other = of(text(), &[(28, 936)], b"");
    assert_eq!(other.encoding(), Err(MobiError::UnknownEncoding(936)));
    assert_eq!(other.text(), Ok(one()));

    for (begins, length) in [(248, 1), (u32::MAX, 1), (0, 249), (100, u32::MAX)] {
        let nameless = of(text(), &[(84, begins), (88, length)], b"");
        assert_eq!(
            nameless.title(),
            Err(MobiError::TitleOutOfPlace),
            "{begins}, {length}"
        );
        assert_eq!(nameless.text(), Ok(one()));
    }

    let stated = [(128, 0x40)];
    let good = metadata(&[(100, b"one"), (101, b"two")]);
    assert_eq!(
        of(text(), &stated, &good).metadata().map(|r| r.len()),
        Ok(2)
    );
    let changed = |at: usize, number: u32| {
        let mut bytes = good.clone();
        bytes[at..at + 4].copy_from_slice(&number.to_be_bytes());
        bytes
    };
    for behind in [
        vec![],
        b"EXTX".to_vec(),
        good[..good.len() - 3].to_vec(),
        changed(4, 11),
        changed(4, 1_000),
        changed(8, 3),
        changed(16, 7),
        changed(16, 12 + 11 + 1),
        changed(27, u32::MAX),
    ] {
        let read = of(text(), &stated, &behind);
        assert_eq!(
            read.metadata(),
            Err(MobiError::MetadataMalformed),
            "{behind:02X?}"
        );
        assert_eq!(read.text(), Ok(one()));
    }
}

/// **A book that any one byte of was changed is read or refused**, all of it that can be
/// asked for, and comes to no more than its records can hold.
#[test]
fn a_book_with_a_byte_changed_is_read_or_refused() {
    let behind = metadata(&[(100, b"Lewis Carroll"), (201, &[0, 0, 0, 1])]);
    let fields = with(&[(84, 100), (88, 9), (128, 0x40), (240, 3)]);
    let first = first_record(text_header(2, 30, 2, 0), 232, &fields, &behind);
    let one = [
        &b"One\xECine, \x80\x2A\x02\xE2\x82"[..],
        b"\xAC\x81",
        b"\x81",
    ]
    .concat();
    let file = database("a", b"BOOKMOBI", &[first, one, b"two\x80\x80\x81".to_vec()]);
    let whole = MobiBook::read(file.clone()).expect("a book");
    assert!(whole.text().is_err() && whole.metadata().is_ok());
    let mut opened = 0;
    for at in 0..file.len() {
        for changed in [0, 0x7F, 0x80, 0xFF, file[at] ^ 1, file[at].wrapping_add(1)] {
            let mut file = file.clone();
            file[at] = changed;
            let Ok(book) = MobiBook::read(file) else {
                continue;
            };
            opened += 1;
            let _ = (book.title(), book.metadata(), book.encoding());
            for number in 0..usize::from(book.header.text_records).min(9) {
                let stored = book
                    .database
                    .record(number + 1)
                    .map_or(0, |bytes| bytes.len());
                let text = book.text_record(number).unwrap_or_default();
                assert!(text.len() <= 5 * stored, "byte {at} as {changed}");
            }
        }
    }
    assert!(
        opened > 2 * file.len(),
        "{opened} of {} were read",
        6 * file.len()
    );
}

/// Every error says what it is, in words of its own.
#[test]
fn each_refusal_is_told_apart() {
    let all = [
        MobiError::Truncated,
        MobiError::RecordOutOfPlace(1),
        MobiError::NotABook,
        MobiError::NoSuchRecord(1),
        MobiError::HeaderCut,
        MobiError::TooFewRecords,
        MobiError::UnknownCompression(3),
        MobiError::HuffmanCompressed,
        MobiError::Encrypted(2),
        MobiError::UnknownEncoding(936),
        MobiError::MetadataMalformed,
        MobiError::TitleOutOfPlace,
        MobiError::TrailerMalformed(1),
        MobiError::TextMalformed(1),
    ];
    let mut said: Vec<String> = all.iter().map(ToString::to_string).collect();
    said.sort();
    said.dedup();
    assert_eq!(said.len(), all.len());
}
