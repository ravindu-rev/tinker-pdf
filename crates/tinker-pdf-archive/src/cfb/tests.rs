//! What the compound file reader is held to: files written here from [MS-CFB]'s own
//! layout, in both versions, with their sectors in every order, and the one that the
//! specification works through (its chapter 3).
//!
//! The writer below knows nothing of the reader. It lays a tree of storages and
//! streams out as section 2 says a file is: every sector in the FAT, the FAT in the
//! DIFAT, small streams in the mini stream, and each storage's entries in a
//! red-black tree by the order that 2.6.4 defines.

use super::*;

/// What a file is made of.
#[derive(Clone, Debug)]
enum Node {
    Storage(&'static str, Vec<Node>),
    Stream(String, Vec<u8>),
}

impl Node {
    fn name(&self) -> &str {
        match self {
            Node::Storage(name, _) => name,
            Node::Stream(name, _) => name,
        }
    }
}

fn stream(name: &str, data: Vec<u8>) -> Node {
    Node::Stream(name.to_owned(), data)
}

/// `len` bytes that say where they are, so that one sector for another is seen.
fn bytes(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 7) as u8
    };
    (0..len).map(|_| next()).collect()
}

/// The numbers under `n`, in an order that `seed` picks; their own for none.
fn order(n: u32, seed: Option<u32>) -> Vec<u32> {
    let mut order: Vec<u32> = (0..n).collect();
    if let Some(seed) = seed {
        let picks = bytes(4 * order.len(), seed);
        for (at, pick) in picks.chunks_exact(4).enumerate().skip(1) {
            let pick = u32::from_le_bytes(pick.try_into().expect("four")) as usize;
            order.swap(at, pick % (at + 1));
        }
    }
    order
}

/// An entry as it is laid out: its node, and the numbers that lead on from it.
struct Slot<'n> {
    node: Option<&'n Node>,
    left: u32,
    right: u32,
    child: u32,
    is_red: bool,
    start: u32,
}

/// A file to be written: how its sectors are and in which order they lie.
#[derive(Clone, Copy)]
struct Writer {
    version: u16,
    shuffled: Option<u32>,
}

/// Where things came to lie, for a test that damages them.
struct Written {
    bytes: Vec<u8>,
    sector: usize,
    fat: Vec<u32>,
    directory: Vec<u32>,
    mini_fat: Vec<u32>,
    mini: Vec<u32>,
    /// The sectors of each stream by its name, or its sectors of the mini stream.
    streams: Vec<(String, Vec<u32>)>,
}

impl Written {
    /// Where sector `at` begins.
    fn offset(&self, at: u32) -> usize {
        (at as usize + 1) * self.sector
    }

    /// Where the FAT's number for sector `at` stands in the file.
    fn fat_entry(&self, at: u32) -> usize {
        let per_sector = self.sector / 4;
        self.offset(self.fat[at as usize / per_sector]) + at as usize % per_sector * 4
    }

    /// Where the mini FAT's number for mini sector `at` stands.
    fn mini_fat_entry(&self, at: u32) -> usize {
        let per_sector = self.sector / 4;
        self.offset(self.mini_fat[at as usize / per_sector]) + at as usize % per_sector * 4
    }

    /// Where the directory entry named `name` stands.
    fn entry(&self, name: &str) -> usize {
        let name: Vec<u8> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let sectors = self.directory.iter().map(|&at| self.offset(at));
        let mut entries = sectors.flat_map(|at| (at..at + self.sector).step_by(ENTRY_LEN));
        entries
            .find(|&at| self.bytes[at..].starts_with(&name))
            .expect("an entry of that name")
    }

    fn put(&mut self, at: usize, number: u32) {
        self.bytes[at..at + 4].copy_from_slice(&number.to_le_bytes());
    }

    fn chain(&self, name: &str) -> &[u32] {
        let mut streams = self.streams.iter();
        &streams
            .find(|stream| stream.0 == name)
            .expect("the stream")
            .1
    }

    fn open(&self) -> Archive<'_> {
        Archive::open(&self.bytes, &Limits::DEFAULT).expect("it opens")
    }
}

impl Writer {
    fn write(self, root: &[Node]) -> Written {
        let sector = if self.version == 3 { 512 } else { 4_096 };
        let per_sector = sector / 4;

        // The directory: a storage's entries side by side, sorted and made a tree.
        let mut slots = vec![Slot {
            node: None,
            left: FREE,
            right: FREE,
            child: FREE,
            is_red: false,
            start: END_OF_CHAIN,
        }];
        slots[0].child = self.siblings(root, &mut slots);

        // The mini stream and its table, then every chain of the FAT.
        let small: usize = slots
            .iter()
            .filter_map(Slot::small)
            .map(|s| s.len().div_ceil(64))
            .sum();
        let mut mini_places = order(small as u32, self.shuffled).into_iter();
        let mut mini_table = vec![FREE; small];
        let mut mini = vec![0u8; small * 64];
        let mut streams = Vec::new();
        for slot in &mut slots {
            let Some(data) = slot.small() else { continue };
            let places: Vec<u32> = data
                .chunks(64)
                .map(|_| mini_places.next().unwrap())
                .collect();
            for (chunk, &place) in data.chunks(64).zip(&places) {
                mini[place as usize * 64..][..chunk.len()].copy_from_slice(chunk);
            }
            chain(&mut mini_table, &places);
            slot.start = places[0];
            streams.push((slot.node.unwrap().name().to_owned(), places));
        }
        let numbers = |table: &[u32]| -> Vec<u8> {
            let mut out: Vec<u8> = table.iter().flat_map(|n| n.to_le_bytes()).collect();
            out.resize(out.len().next_multiple_of(sector), 0xFF);
            out
        };
        let mini_fat = numbers(&mini_table);
        let of = |len: usize| len.div_ceil(sector);
        let large: usize = slots
            .iter()
            .filter_map(Slot::large)
            .map(|s| of(s.len()))
            .sum();
        let directory_len = of(slots.len() * ENTRY_LEN);
        let data = large + of(mini.len()) + of(mini_fat.len()) + directory_len;
        // The FAT covers itself and the DIFAT, so each is as long as both need.
        let (mut fat_len, mut difat_len) = (0, 0);
        loop {
            let covered = (data + fat_len + difat_len).div_ceil(per_sector);
            let listed = covered.saturating_sub(109).div_ceil(per_sector - 1);
            if (covered, listed) == (fat_len, difat_len) {
                break;
            }
            (fat_len, difat_len) = (covered, listed);
        }
        let count = data + fat_len + difat_len;
        let mut places = order(count as u32, self.shuffled.map(|seed| !seed)).into_iter();
        let mut take = |n: usize| -> Vec<u32> { places.by_ref().take(n).collect() };
        let mut table = vec![FREE; count];
        let mut out = vec![0u8; sector * (count + 1)];
        let put = |out: &mut [u8], places: &[u32], data: &[u8]| {
            for (chunk, &place) in data.chunks(sector).zip(places) {
                out[(place as usize + 1) * sector..][..chunk.len()].copy_from_slice(chunk);
            }
        };

        let fat = take(fat_len);
        let difat = take(difat_len);
        let directory = take(directory_len);
        chain(&mut table, &directory);
        let mini_fat_at = take(of(mini_fat.len()));
        chain(&mut table, &mini_fat_at);
        put(&mut out, &mini_fat_at, &mini_fat);
        let mini_at = take(of(mini.len()));
        chain(&mut table, &mini_at);
        put(&mut out, &mini_at, &mini);
        slots[0].start = mini_at.first().copied().unwrap_or(END_OF_CHAIN);
        for slot in &mut slots {
            let Some(data) = slot.large() else { continue };
            let at = take(of(data.len()));
            chain(&mut table, &at);
            put(&mut out, &at, data);
            slot.start = at[0];
            streams.push((slot.node.unwrap().name().to_owned(), at));
        }
        let entries: Vec<u8> = slots
            .iter()
            .flat_map(|slot| slot.entry(mini.len()))
            .collect();
        put(&mut out, &directory, &entries);
        // An entry that is nothing's has no siblings and no children (2.6.3).
        for unused in slots.len()..directory_len * sector / ENTRY_LEN {
            let at = (directory[unused * ENTRY_LEN / sector] as usize + 1) * sector
                + unused * ENTRY_LEN % sector;
            out[at + 68..at + 80].fill(0xFF);
        }
        for &at in &fat {
            table[at as usize] = 0xFFFF_FFFD;
        }
        for &at in &difat {
            table[at as usize] = 0xFFFF_FFFC;
        }
        put(&mut out, &fat, &numbers(&table));
        for (nth, (&at, listed)) in difat
            .iter()
            .zip(fat[109.min(fat.len())..].chunks(per_sector - 1))
            .enumerate()
        {
            let mut listed = listed.to_vec();
            listed.resize(per_sector - 1, FREE);
            listed.push(difat.get(nth + 1).copied().unwrap_or(END_OF_CHAIN));
            put(&mut out, &[at], &numbers(&listed));
        }

        // The header (2.2).
        let mut header = SIGNATURE.to_vec();
        header.extend_from_slice(&[0; 16]);
        for short in [
            0x3E,
            self.version,
            0xFFFE,
            sector.trailing_zeros() as u16,
            6,
            0,
            0,
            0,
        ] {
            header.extend_from_slice(&short.to_le_bytes());
        }
        let first = |at: &[u32]| at.first().copied().unwrap_or(END_OF_CHAIN);
        for long in [
            if self.version == 3 {
                0
            } else {
                directory.len() as u32
            },
            fat.len() as u32,
            first(&directory),
            0,
            4_096,
            first(&mini_fat_at),
            mini_fat_at.len() as u32,
            first(&difat),
            difat.len() as u32,
        ] {
            header.extend_from_slice(&long.to_le_bytes());
        }
        assert_eq!(header.len(), 76);
        for nth in 0..109 {
            header.extend_from_slice(&fat.get(nth).copied().unwrap_or(FREE).to_le_bytes());
        }
        out[..512].copy_from_slice(&header);
        Written {
            bytes: out,
            sector,
            fat,
            directory,
            mini_fat: mini_fat_at,
            mini: mini_at,
            streams,
        }
    }

    /// Lays the entries of one storage out as a red-black tree, and gives its top.
    fn siblings<'n>(self, nodes: &'n [Node], slots: &mut Vec<Slot<'n>>) -> u32 {
        let mut sorted: Vec<&Node> = nodes.iter().collect();
        sorted.sort_by_key(|node| {
            let capitals = node.name().encode_utf16().map(|unit| {
                let capital = char::from_u32(unit.into()).map(|c| c.to_uppercase().next().unwrap());
                capital.map_or(unit, |c| c as u16)
            });
            (
                node.name().encode_utf16().count(),
                capitals.collect::<Vec<_>>(),
            )
        });
        let first = slots.len();
        for node in &sorted {
            slots.push(Slot {
                node: Some(node),
                left: FREE,
                right: FREE,
                child: FREE,
                is_red: false,
                start: 0,
            });
        }
        // Halved again and again, a list is a tree whose levels are full but for
        // the last: red there, black above, it has as many blacks down every way.
        let full = (sorted.len() + 1).ilog2();
        let top = halved(first, sorted.len(), 0, full, slots);
        for (at, node) in sorted.into_iter().enumerate() {
            if let Node::Storage(_, children) = node {
                slots[first + at].child = self.siblings(children, slots);
            }
        }
        top
    }
}

fn halved(first: usize, len: usize, level: u32, full: u32, slots: &mut [Slot<'_>]) -> u32 {
    if len == 0 {
        return FREE;
    }
    let middle = len / 2;
    let left = halved(first, middle, level + 1, full, slots);
    let right = halved(first + middle + 1, len - middle - 1, level + 1, full, slots);
    let slot = &mut slots[first + middle];
    (slot.left, slot.right, slot.is_red) = (left, right, level == full);
    (first + middle) as u32
}

/// Writes a chain into its table.
fn chain(table: &mut [u32], places: &[u32]) {
    for (at, &place) in places.iter().enumerate() {
        table[place as usize] = places.get(at + 1).copied().unwrap_or(END_OF_CHAIN);
    }
}

impl<'n> Slot<'n> {
    fn data(&self) -> Option<&'n [u8]> {
        match self.node {
            Some(Node::Stream(_, data)) if !data.is_empty() => Some(data),
            _ => None,
        }
    }

    fn small(&self) -> Option<&'n [u8]> {
        self.data().filter(|data| data.len() < 4_096)
    }

    fn large(&self) -> Option<&'n [u8]> {
        self.data().filter(|data| data.len() >= 4_096)
    }

    /// The 128 bytes of 2.6.1.
    fn entry(&self, mini: usize) -> Vec<u8> {
        let name = self.node.map_or("Root Entry", Node::name);
        let mut out: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let len = out.len() as u16 + 2;
        assert!(len <= 64, "{name}");
        out.resize(64, 0);
        out.extend_from_slice(&len.to_le_bytes());
        let kind = match self.node {
            None => 5,
            Some(Node::Storage(..)) => 1,
            Some(Node::Stream(..)) => 2,
        };
        out.extend_from_slice(&[kind, u8::from(!self.is_red)]);
        for link in [self.left, self.right, self.child] {
            out.extend_from_slice(&link.to_le_bytes());
        }
        let is_stream = kind == 2;
        // A class, flags and times that say which storage they are of.
        let mark = if is_stream { 0 } else { len as u8 };
        out.extend_from_slice(&[mark; 16]);
        out.extend_from_slice(&u32::from(mark).to_le_bytes());
        out.extend_from_slice(&(u64::from(mark) << 40).to_le_bytes());
        out.extend_from_slice(&(u64::from(mark) << 41).to_le_bytes());
        out.extend_from_slice(&self.start.to_le_bytes());
        let size = match self.node {
            None => mini,
            Some(Node::Storage(..)) => 0,
            Some(Node::Stream(_, data)) => data.len(),
        };
        out.extend_from_slice(&(size as u64).to_le_bytes());
        out
    }
}

const WRITERS: [Writer; 6] = [
    Writer {
        version: 3,
        shuffled: None,
    },
    Writer {
        version: 4,
        shuffled: None,
    },
    Writer {
        version: 3,
        shuffled: Some(1),
    },
    Writer {
        version: 4,
        shuffled: Some(1),
    },
    Writer {
        version: 3,
        shuffled: Some(77),
    },
    Writer {
        version: 4,
        shuffled: Some(77),
    },
];

/// Holds what `archive` says of storage `at` to what it was written of, all the way
/// down.
#[track_caller]
fn holds(archive: &Archive<'_>, at: usize, nodes: &[Node]) {
    let children = archive.children(at);
    assert_eq!(
        children.len(),
        nodes.len(),
        "in {:?}",
        archive.entries()[at]
    );
    for node in nodes {
        let entry = archive.child(at, node.name()).expect("the entry");
        assert_eq!(entry.name, node.name());
        assert_eq!(entry.parent, Some(at));
        assert_eq!(&archive.entries()[entry.index], entry);
        match node {
            Node::Storage(_, children) => {
                let mark = (entry.name.encode_utf16().count() * 2 + 2) as u8;
                assert_eq!((entry.kind, entry.size), (Kind::Storage, 0));
                assert_eq!(entry.class_id, [mark; 16]);
                assert_eq!(entry.state_bits, u32::from(mark));
                assert_eq!(entry.created, u64::from(mark) << 40);
                assert_eq!(entry.modified, u64::from(mark) << 41);
                assert_eq!(archive.read(entry.index), Err(EntryError::NotAStream));
                holds(archive, entry.index, children);
            }
            Node::Stream(name, data) => {
                assert_eq!((entry.kind, entry.size), (Kind::Stream, data.len() as u64));
                let read = archive.read(entry.index).expect("its bytes");
                assert!(read == &data[..], "{name}: other bytes");
            }
        }
    }
}

/// Streams about every length at which something changes: none, a mini sector, the
/// length that leaves the mini stream, and a sector of either size.
fn every_length() -> Vec<Node> {
    let lengths = [
        0, 1, 63, 64, 65, 128, 511, 512, 513, 4_032, 4_095, 4_096, 4_097, 4_608, 8_191, 8_192,
        8_193, 70_000,
    ];
    let one = |(at, len): (usize, &usize)| stream(&format!("{len} bytes"), bytes(*len, at as u32));
    lengths.iter().enumerate().map(one).collect()
}

/// A tree as an Outlook message or an old Office document has one.
fn message() -> Vec<Node> {
    let attachment = |name, seed| {
        Node::Storage(
            name,
            vec![
                stream("__substg1.0_37010102", bytes(9_000 + seed as usize, seed)),
                stream("__substg1.0_3707001F", b"n\0a\0m\0e\0".to_vec()),
                stream("__properties_version1.0", bytes(200, seed)),
                Node::Storage("inner", vec![stream("deep", bytes(30, seed + 1))]),
            ],
        )
    };
    vec![
        stream("__properties_version1.0", bytes(1_000, 3)),
        stream("\u{5}SummaryInformation", bytes(300, 4)),
        stream("Grüße, 你好 🙂", bytes(5_000, 5)),
        attachment("__attach_version1.0_#00000000", 6),
        attachment("__attach_version1.0_#00000001", 60),
        Node::Storage("empty", Vec::new()),
        Node::Storage("full", every_length()),
    ]
}

/// **Every stream comes back byte for byte**, out of files of both versions whose
/// sectors lie in their order and in no order.
#[test]
fn every_stream_comes_back_byte_for_byte() {
    for nodes in [every_length(), message(), Vec::new()] {
        for writer in WRITERS {
            let written = writer.write(&nodes);
            let archive = written.open();
            assert_eq!(archive.warnings(), [], "version {}", writer.version);
            let root = &archive.entries()[0];
            assert_eq!((root.name.as_str(), root.kind), ("Root Entry", Kind::Root));
            assert_eq!((root.parent, root.class_id), (None, [22; 16]));
            holds(&archive, 0, &nodes);
            for entry in archive.entries() {
                let is_lent = matches!(archive.read(entry.index), Ok(Cow::Borrowed(_)));
                let lies_whole = entry.kind == Kind::Stream && writer.shuffled.is_none();
                assert!(is_lent || !lies_whole, "{}: copied", entry.name);
            }
        }
    }
}

/// **A file whose FAT is longer than the header can list** has the rest of the list
/// in sectors of its own: past 109 sectors of the FAT, which is 7 MB of the smaller
/// ones, and past what one such sector lists.
#[test]
fn a_long_file_is_found_by_the_difat() {
    for (len, listed) in [(7_100_000, 1), (15_300_000, 2)] {
        for shuffled in [None, Some(9)] {
            let nodes = [
                stream("short", bytes(100, 9)),
                stream("middling", bytes(100_000, 10)),
                stream("the long one", bytes(len, 8)),
            ];
            let writer = Writer {
                version: 3,
                shuffled,
            };
            let mut written = writer.write(&nodes);
            assert_eq!(le32(&written.bytes, 72), Some(listed), "{len}");
            let archive = written.open();
            assert_eq!(archive.warnings(), []);
            holds(&archive, 0, &nodes);

            // The list led back to its own beginning: what the header lists of the
            // FAT is still the FAT.
            let first = le32(&written.bytes, 68).expect("the list goes on");
            written.put(written.offset(first) + 508, first);
            let archive = written.open();
            assert_eq!(archive.warnings()[0], Warning::TableCut, "{len}");
            let read = |name| archive.read(archive.find(name).expect("it is listed").index);
            if listed == 1 {
                assert_eq!(archive.warnings().len(), 1);
                holds(&archive, 0, &nodes);
            } else {
                assert_eq!(archive.warnings()[1], Warning::HeaderDisagrees);
                assert_eq!(read("the long one"), Err(EntryError::Truncated));
                if shuffled.is_none() {
                    assert!(read("middling").as_deref() == Ok(&bytes(100_000, 10)[..]));
                }
            }
        }
    }
}

/// **The file that the specification works through** (chapter 3), field by field: a
/// storage in the root, and in it a stream of 544 bytes in the mini stream.
#[test]
fn the_specifications_own_example_opens() {
    let mut file = vec![0u8; 512 * 6];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    put(0x18, &[0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6]);
    for (at, number) in [(0x2C, 1), (0x30, 1), (0x38, 0x1000), (0x3C, 2), (0x40, 1)] {
        put(at, &u32::to_le_bytes(number));
    }
    put(0x44, &END_OF_CHAIN.to_le_bytes());
    put(0x50, &[0xFF; 432]);
    // Sector 0, the FAT; sector 2, the mini FAT.
    put(0x200, &[0xFF; 512]);
    for (at, number) in [0xFFFF_FFFD, END_OF_CHAIN, END_OF_CHAIN, 4, END_OF_CHAIN]
        .into_iter()
        .enumerate()
    {
        put(0x200 + 4 * at, &number.to_le_bytes());
    }
    put(0x600, &[0xFF; 512]);
    for at in 0..8 {
        put(0x600 + 4 * at, &(at as u32 + 1).to_le_bytes());
    }
    put(0x620, &END_OF_CHAIN.to_le_bytes());
    // Sector 1, the directory: the root, `Storage 1`, `Stream 1` and one unused.
    let class = |first| {
        let mut class = vec![0, first, 0x61, 0x56, 0x54, 0xC1, 0xCE, 0x11];
        class.extend_from_slice(&[0x85, 0x53, 0, 0xAA, 0, 0xA1, 0xF9, 0x5B]);
        class
    };
    let (made, changed) = (0x01BA_B44B_12F9_8800u64, 0x01BA_B44B_1392_1E80u64);
    for (at, name, tail) in [
        (0x400, "Root Entry", [0x16, 0, 5, 1]),
        (0x480, "Storage 1", [0x14, 0, 1, 1]),
        (0x500, "Stream 1", [0x12, 0, 2, 1]),
        (0x580, "", [0, 0, 0, 0]),
    ] {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(at, &name);
        put(at + 0x40, &tail);
        put(at + 0x44, &[0xFF; 12]);
    }
    put(0x44C, &[1, 0, 0, 0]);
    put(0x4CC, &[2, 0, 0, 0]);
    put(0x450, &class(0x67));
    put(0x4D0, &class(0x61));
    put(0x46C, &changed.to_le_bytes());
    put(0x4E4, &made.to_le_bytes());
    put(0x4EC, &changed.to_le_bytes());
    put(0x474, &[3, 0, 0, 0, 0x40, 2]);
    put(0x578, &[0x20, 2]);
    // Sectors 3 and 4, the mini stream.
    let data: Vec<u8> = b"Data for stream 1"
        .iter()
        .copied()
        .cycle()
        .take(544)
        .collect();
    put(0x800, &data);

    let archive = Archive::open(&file, &Limits::DEFAULT).expect("it opens");
    assert_eq!(archive.warnings(), []);
    let names: Vec<&str> = archive.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Root Entry", "Storage 1", "Stream 1"]);
    let storage = archive.find("Storage 1").expect("the storage");
    assert_eq!((storage.created, storage.modified), (made, changed));
    assert_eq!(storage.class_id[..], class(0x61));
    assert_eq!(archive.entries()[0].class_id[..], class(0x67));
    let found = archive.find("Storage 1/Stream 1").expect("the stream");
    assert_eq!((found.size, found.parent), (544, Some(1)));
    assert_eq!(archive.read(found.index).as_deref(), Ok(&data[..]));
}

/// A name is found whatever the case of its letters, by the capital that is one
/// character for one (2.6.4), and a path by the names on it.
#[test]
fn a_name_is_found_by_its_capitals() {
    let nodes = [
        Node::Storage(
            "Ärger",
            vec![stream("straße", vec![1]), stream("\u{149}", vec![2])],
        ),
        stream("ab", vec![3]),
    ];
    let written = WRITERS[0].write(&nodes);
    let archive = written.open();
    for (path, holds) in [
        ("ÄRGER/STRAßE", Some(1)),
        ("ärger/straße", Some(1)),
        // Its capital is two letters, so it has none here.
        ("ärger/STRASSE", None),
        ("ärger/\u{149}", Some(2)),
        ("ärger/ʼN", None),
        ("AB", Some(3)),
        ("abc", None),
        ("a", None),
        ("ab/ab", None),
        ("", None),
    ] {
        let found = archive.find(path).map(|entry| archive.read(entry.index));
        assert_eq!(
            found,
            holds.map(|byte| Ok(Cow::Owned(vec![byte]))),
            "{path}"
        );
    }
    assert_eq!(archive.child(99, "ab"), None);
    assert_eq!(archive.children(99), []);
    assert_eq!(archive.read(99), Err(EntryError::NoSuchEntry));
}

/// The streams of the tests that damage a file: two in the FAT and two in the mini
/// stream, with room between the ends of each.
fn four() -> [Node; 4] {
    [
        stream("one", bytes(20_000, 1)),
        stream("two", bytes(30_000, 2)),
        stream("small", bytes(1_000, 3)),
        stream("tiny", bytes(700, 4)),
    ]
}

/// Which of [`four`] still reads, and why each of the rest does not.
fn outcome(written: &Written) -> [Result<(), EntryError>; 4] {
    let archive = written.open();
    four().map(|node| {
        let Node::Stream(name, data) = node else {
            unreachable!()
        };
        let entry = archive.find(&name).expect("it is listed");
        assert_eq!(entry.size, data.len() as u64, "{name}");
        archive
            .read(entry.index)
            .map(|read| assert!(read == data, "{name}: other bytes"))
    })
}

/// **A chain that comes back to itself, runs into another's, leaves the file or ends
/// early is refused by name**, in the FAT and in the mini FAT, and every other
/// stream of the file is read.
#[test]
fn a_chain_that_loops_or_crosses_is_refused_by_name() {
    use EntryError::{Crosses, Loops, Truncated};
    for writer in WRITERS {
        let whole = writer.write(&four());
        assert_eq!(outcome(&whole), [Ok(()); 4]);
        for (is_mini, one, two) in [(false, "one", "two"), (true, "small", "tiny")] {
            let entry = |at| {
                if is_mini {
                    whole.mini_fat_entry(at)
                } else {
                    whole.fat_entry(at)
                }
            };
            let (first, second) = (whole.chain(one), whole.chain(two));
            assert!(first.len() > 2 && second.len() > 2);
            let last = *first.last().unwrap();
            for (what, at, number, damaged, other) in [
                (
                    "back to its beginning",
                    first[1],
                    first[0],
                    Err(Loops),
                    Ok(()),
                ),
                ("to itself", first[1], first[1], Err(Loops), Ok(())),
                // The other's own chain is untouched, and yet it is not known whose
                // the sectors were.
                (
                    "into another",
                    first[0],
                    second[1],
                    Err(Crosses),
                    Err(Crosses),
                ),
                (
                    "out of the file",
                    first[0],
                    0x00FF_FFFF,
                    Err(Truncated),
                    Ok(()),
                ),
                (
                    "to an end too early",
                    first[1],
                    END_OF_CHAIN,
                    Err(Truncated),
                    Ok(()),
                ),
                ("to a free sector", first[1], FREE, Err(Truncated), Ok(())),
                // What follows the sector that ends a stream is no part of it.
                ("on from its end", last, second[0], Ok(()), Ok(())),
            ] {
                let mut damaged_file = writer.write(&four());
                damaged_file.put(entry(at), number);
                let read = outcome(&damaged_file);
                let (mine, rest) = if is_mini {
                    (&read[2..], &read[..2])
                } else {
                    (&read[..2], &read[2..])
                };
                assert_eq!(mine, [damaged, other], "{one} led {what}");
                assert_eq!(rest, [Ok(()); 2], "{one} led {what}");
            }
        }
        // Into the file's own tables: the stream is refused, and they are not.
        for table in [
            whole.fat[0],
            whole.directory[0],
            whole.mini_fat[0],
            whole.mini[0],
        ] {
            let mut damaged = writer.write(&four());
            damaged.put(whole.fat_entry(whole.chain("one")[0]), table);
            assert_eq!(outcome(&damaged), [Err(Crosses), Ok(()), Ok(()), Ok(())]);
            // And one that begins there.
            let mut damaged = writer.write(&four());
            damaged.put(whole.entry("one") + 116, table);
            assert_eq!(outcome(&damaged), [Err(Crosses), Ok(()), Ok(()), Ok(())]);
        }
    }
}

/// A size that is not its chain's: more than the chain has, more than the file has,
/// and less, which is what is read.
#[test]
fn a_size_that_is_not_the_chains_is_held_to_the_chain() {
    for writer in WRITERS {
        let whole = writer.write(&four());
        let at = whole.entry("one") + 120;
        for (size, expected) in [
            (20_000u64 + whole.sector as u64, Err(EntryError::Truncated)),
            (1 << 40, Err(EntryError::Truncated)),
            (u64::MAX, Err(EntryError::Truncated)),
            (6_000, Ok(6_000)),
        ] {
            // Version 3 has no upper half of a size, and says to pass over it.
            let is_garbage = writer.version == 3 && size == 1 << 40;
            let mut damaged = writer.write(&four());
            damaged.bytes[at..at + 8].copy_from_slice(&size.to_le_bytes());
            let archive = damaged.open();
            let entry = archive.find("one").expect("it is listed");
            let read = archive.read(entry.index).map(|read| read.len());
            if is_garbage {
                assert_eq!((entry.size, read), (0, Ok(0)));
            } else {
                assert_eq!(read, expected, "{size}");
            }
        }
        // The upper half over a size that is right.
        let mut noted = writer.write(&four());
        noted.put(at + 4, 0xCDCD_CDCD);
        if writer.version == 3 {
            assert_eq!(outcome(&noted), [Ok(()); 4]);
        } else {
            let archive = noted.open();
            let entry = archive.find("one").expect("it is listed");
            assert_eq!(archive.read(entry.index), Err(EntryError::Truncated));
        }
    }
}

/// **The directory's tree may lead anywhere and every entry is listed once**: to
/// itself, to its storage, to the root, to an entry that is not there, and to one
/// that is unused; and a list of siblings as long as the directory is no deeper than
/// a tree of them.
#[test]
fn a_directory_that_leads_round_is_walked_once() {
    let nodes = [
        Node::Storage("in", vec![stream("a", vec![1]), stream("bb", vec![2])]),
        stream("ccc", vec![3]),
        stream("dddd", vec![4]),
    ];
    for writer in WRITERS {
        let whole = writer.write(&nodes);
        let ids = |archive: &Archive<'_>| {
            let mut names: Vec<String> = archive.entries()[1..]
                .iter()
                .map(|e| e.name.clone())
                .collect();
            names.sort();
            names
        };
        assert_eq!(ids(&whole.open()), ["a", "bb", "ccc", "dddd", "in"]);
        // "ccc" is the top of the root's tree, with "in" and "dddd" beside it: 1, 2
        // and 3 of the directory, and "a" and "bb" 4 and 5.
        for (what, name, field, to, listed) in [
            (
                "a sibling is itself",
                "in",
                68,
                1,
                &["a", "bb", "ccc", "dddd", "in"][..],
            ),
            (
                "a sibling is the one above",
                "in",
                72,
                2,
                &["a", "bb", "ccc", "dddd", "in"],
            ),
            (
                "a sibling is the root",
                "dddd",
                72,
                0,
                &["a", "bb", "ccc", "dddd", "in"],
            ),
            (
                "a child is its own storage",
                "in",
                76,
                1,
                &["ccc", "dddd", "in"],
            ),
            ("a sibling is not there", "ccc", 68, 4_000, &["ccc", "dddd"]),
            (
                "a sibling is unused",
                "dddd",
                72,
                6,
                &["a", "bb", "ccc", "dddd", "in"],
            ),
        ] {
            let mut damaged = writer.write(&nodes);
            damaged.put(whole.entry(name) + field, to);
            let archive = damaged.open();
            assert_eq!(ids(&archive), listed, "{what}");
            assert_eq!(archive.warnings(), [Warning::BadEntry { id: to }], "{what}");
        }
    }
    // A thousand siblings each the next one's, which no writer that keeps its
    // colours makes: the walk holds them on the heap.
    let nodes: Vec<Node> = (0..1_000)
        .map(|at| stream(&format!("{at:04}"), vec![at as u8]))
        .collect();
    for field in [68, 72] {
        let mut list = WRITERS[0].write(&nodes);
        for at in 0..1_000u32 {
            let entry = list.entry(&format!("{at:04}"));
            list.put(entry + 68, FREE);
            list.put(entry + 72, FREE);
            list.put(entry + field, if at < 999 { at + 2 } else { FREE });
        }
        let root = list.entry("Root Entry");
        list.put(root + 76, 1);
        let archive = list.open();
        assert_eq!(archive.warnings(), []);
        holds(&archive, 0, &nodes);
    }
}

/// What stands in the header, and what is refused of it.
#[test]
fn a_header_is_held_to_what_the_file_is_read_by() {
    let whole = WRITERS[0].write(&four());
    let refused = |at: usize, value: &[u8]| {
        let mut bytes = whole.bytes.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        Archive::open(bytes, &Limits::DEFAULT).err()
    };
    assert_eq!(refused(0, &[0xD1]), Some(Error::NotACompoundFile));
    assert_eq!(refused(26, &[5, 0]), Some(Error::UnsupportedVersion(5)));
    assert_eq!(refused(26, &[2, 0]), Some(Error::UnsupportedVersion(2)));
    assert_eq!(refused(30, &[10, 0]), Some(Error::BadHeader));
    assert_eq!(refused(32, &[7, 0]), Some(Error::BadHeader));
    assert_eq!(refused(48, &[0xFF; 4]), Some(Error::NoRoot));
    let at_a_stream = whole.chain("one")[0].to_le_bytes();
    assert_eq!(refused(48, &at_a_stream), Some(Error::NoRoot));
    for len in [0, 7] {
        let refusal = Archive::open(&whole.bytes[..len], &Limits::DEFAULT).err();
        assert_eq!(refusal, Some(Error::NotACompoundFile));
        assert!(!is_compound_file(&whole.bytes[..len]));
    }
    for len in [8, 511] {
        let refusal = Archive::open(&whole.bytes[..len], &Limits::DEFAULT).err();
        assert_eq!(refusal, Some(Error::BadHeader));
        assert!(is_compound_file(&whole.bytes[..len]));
    }
    // A count that is not what there is, and the size of sectors of the other
    // version, are said and read past.
    for (at, value) in [(44, 9u32), (64, 7), (72, 1)] {
        let mut other = WRITERS[0].write(&four());
        other.put(at, value);
        assert_eq!(other.open().warnings(), [Warning::HeaderDisagrees], "{at}");
        assert_eq!(outcome(&other), [Ok(()); 4]);
    }
    let mut other = WRITERS[1].write(&four());
    other.bytes[26] = 3;
    assert_eq!(other.open().warnings(), [Warning::HeaderDisagrees]);
    assert_eq!(outcome(&other), [Ok(()); 4]);
}

/// The tables themselves led round: what they say no longer is not known, what they
/// still say is read, and each is warned of by name.
#[test]
fn a_table_that_leads_round_is_read_as_far_as_it_goes() {
    for writer in WRITERS {
        // The directory's own chain: round, out of the file, and to an early end.
        let many: Vec<Node> = (0..200)
            .map(|at| stream(&format!("{at:03}"), vec![7]))
            .collect();
        let whole = writer.write(&many);
        assert!(whole.directory.len() > 2);
        for to in [whole.directory[0], 0x00FF_FFFF, FREE] {
            let mut damaged = writer.write(&many);
            damaged.put(whole.fat_entry(whole.directory[1]), to);
            let archive = damaged.open();
            assert_eq!(archive.warnings()[0], Warning::DirectoryCut, "{to:X}");
            assert!(archive.entries().len() < 200);
            for entry in &archive.entries()[1..] {
                assert_eq!(archive.read(entry.index).as_deref(), Ok(&[7][..]));
            }
        }
        // The mini stream's chain: what is there of it still holds its streams.
        let whole = writer.write(&four());
        let mini: Vec<Node> = (0..64)
            .map(|at| stream(&format!("{at:02}"), bytes(1_000, at)))
            .collect();
        let whole_mini = writer.write(&mini);
        for to in [whole_mini.mini[0], 0x00FF_FFFF, END_OF_CHAIN] {
            let mut damaged = writer.write(&mini);
            damaged.put(whole_mini.fat_entry(whole_mini.mini[1]), to);
            let archive = damaged.open();
            assert_eq!(archive.warnings(), [Warning::MiniStreamCut], "{to:X}");
            let mut read = 0;
            for (at, node) in mini.iter().enumerate() {
                let entry = archive.find(node.name()).expect("it is listed");
                match archive.read(entry.index) {
                    Ok(data) => {
                        assert!(data == bytes(1_000, at as u32), "{at}: other bytes");
                        read += 1;
                    }
                    Err(why) => assert_eq!(why, EntryError::Truncated, "{at}"),
                }
            }
            assert!(read < 64, "{read}");
            if writer.shuffled.is_none() {
                assert!(read > 0, "nothing of what is there was read");
            }
        }
        // A sector of the FAT that is not in the file, and one listed twice. It is
        // all of this file's, so nothing is found past the first sector of a chain.
        for to in [0x00FF_FFFF, whole.directory[0]] {
            let mut damaged = writer.write(&four());
            damaged.put(HEADER_DIFAT, to);
            let Ok(archive) = Archive::open(&damaged.bytes, &Limits::DEFAULT) else {
                // The directory was the sector listed twice.
                assert_eq!(to, whole.directory[0]);
                continue;
            };
            assert_eq!(archive.warnings()[0], Warning::TableCut);
            let found: Vec<bool> = four()
                .iter()
                .map(|node| {
                    let Node::Stream(name, data) = node else {
                        unreachable!()
                    };
                    // What stood on the directory's second sector is not listed.
                    let Some(entry) = archive.find(name) else {
                        return false;
                    };
                    let read = archive.read(entry.index);
                    assert!(
                        read.as_deref() == Ok(&data[..]) || read == Err(EntryError::Truncated),
                        "{name}: other bytes"
                    );
                    read.is_ok()
                })
                .collect();
            assert_eq!(found[..2], [false; 2]);
        }
    }
}

/// A name that is none: a length the format does not have, and half of a pair.
#[test]
fn a_name_that_is_damaged_is_read_as_far_as_it_goes() {
    let nodes = [stream("Grüße", vec![1])];
    for (length, is_named) in [
        (12u8, true),
        (0, false),
        (3, false),
        (66, false),
        (200, false),
    ] {
        let mut written = WRITERS[0].write(&nodes);
        let at = written.entry("Grüße");
        written.bytes[at + 64] = length;
        let archive = written.open();
        assert_eq!(archive.entries()[1].name, "Grüße", "{length}");
        let warned: &[Warning] = if is_named {
            &[]
        } else {
            &[Warning::BadName { index: 1 }]
        };
        assert_eq!(archive.warnings(), warned, "{length}");
    }
    let mut written = WRITERS[0].write(&nodes);
    let at = written.entry("Grüße");
    written.bytes[at + 2..at + 4].copy_from_slice(&0xD83Du16.to_le_bytes());
    let archive = written.open();
    assert_eq!(archive.entries()[1].name, "G\u{FFFD}üße");
    assert_eq!(archive.warnings(), [Warning::BadName { index: 1 }]);
}

/// **More entries than the cap are refused by name**, and as many are not.
#[test]
fn a_file_with_more_entries_than_the_cap_is_refused_by_name() {
    let nodes: Vec<Node> = (0..9)
        .map(|at| stream(&at.to_string(), Vec::new()))
        .collect();
    let written = WRITERS[0].write(&nodes);
    for (max_entries, opens) in [(0, false), (1, false), (9, false), (10, true)] {
        let opened = Archive::open(&written.bytes, &Limits { max_entries });
        match opened {
            Ok(archive) => assert!(opens && archive.entries().len() == 10, "{max_entries}"),
            Err(why) => assert!(!opens && why == Error::TooManyEntries, "{max_entries}"),
        }
    }
    assert_eq!(Limits::default().max_entries, MAX_CFB_ENTRIES);
    // The shipped cap fires too: entries of no bytes, 128 bytes each.
    let nodes: Vec<Node> = (0..MAX_CFB_ENTRIES)
        .map(|at| stream(&at.to_string(), Vec::new()))
        .collect();
    let written = WRITERS[1].write(&nodes);
    let refusal = Archive::open(&written.bytes, &Limits::DEFAULT).err();
    assert_eq!(refusal, Some(Error::TooManyEntries));
}

/// **No damage makes a file more than it is**: whatever byte of the tables is
/// another, and wherever the file is cut, it opens or is refused, every entry reads
/// or says why not, and all that is read is no longer than the file.
#[test]
fn damaged_files_are_read_or_refused_and_never_grow() {
    let nodes = [
        stream("one", bytes(6_000, 1)),
        stream("two", bytes(5_000, 2)),
        stream("small", bytes(300, 3)),
        Node::Storage("in", vec![stream("tiny", bytes(100, 4))]),
    ];
    let check = |bytes: &[u8]| {
        let Ok(archive) = Archive::open(bytes, &Limits::DEFAULT) else {
            return;
        };
        let read: usize = archive
            .entries()
            .iter()
            .filter_map(|entry| archive.read(entry.index).ok().map(|read| (entry, read)))
            .map(|(entry, read)| {
                assert_eq!(read.len() as u64, entry.size, "{entry:?}");
                read.len()
            })
            .sum();
        assert!(read <= bytes.len(), "{read} bytes of {}", bytes.len());
    };
    for writer in [WRITERS[0], WRITERS[2]] {
        let written = writer.write(&nodes);
        let mut tables: Vec<usize> = (0..120).collect();
        for &sector in written.fat.iter().chain(&written.mini_fat) {
            let at = written.offset(sector);
            tables.extend(at..at + 4 * written.bytes.len() / written.sector);
        }
        for &sector in &written.directory {
            let at = written.offset(sector);
            tables.extend(at..at + written.sector);
        }
        tables.retain(|&at| at < written.bytes.len());
        for at in tables {
            for value in [0, 1, 0x7F, 0xFE, 0xFF, written.bytes[at] ^ 1] {
                let mut damaged = written.bytes.clone();
                damaged[at] = value;
                check(&damaged);
            }
        }
        for len in (0..written.bytes.len()).step_by(61) {
            check(&written.bytes[..len]);
        }
    }
}

/// An archive that is handed its bytes keeps them: it reads what one over lent bytes
/// does, and lends out nothing of its own.
#[test]
fn an_archive_handed_its_bytes_reads_as_one_lent_them() {
    let written = WRITERS[0].write(&message());
    let lent = written.open();
    let own: Archive<'static> =
        Archive::open(written.bytes.clone(), &Limits::DEFAULT).expect("it opens");
    assert_eq!(own, lent);
    let mut streams = 0;
    for index in 0..=lent.entries().len() {
        assert_eq!(own.read(index), lent.read(index), "{index}");
        assert!(!matches!(own.read(index), Ok(Cow::Borrowed(_))), "{index}");
        streams += usize::from(matches!(lent.read(index), Ok(Cow::Borrowed(_))));
    }
    assert!(streams > 20, "it lends its streams: {streams}");
}

/// A last sector that a writer did not pad holds what it holds.
#[test]
fn a_file_that_is_not_padded_is_read_to_its_end() {
    let nodes = [stream("one", bytes(5_000, 1))];
    for version in [3, 4] {
        let written = Writer {
            version,
            shuffled: None,
        }
        .write(&nodes);
        let last = *written.chain("one").last().unwrap();
        let end = written.offset(last) + 5_000 % written.sector;
        assert!(end < written.bytes.len(), "the stream lies last");
        let archive = Archive::open(&written.bytes[..end], &Limits::DEFAULT).expect("it opens");
        assert_eq!(archive.warnings(), []);
        holds(&archive, 0, &nodes);
        let cut = Archive::open(&written.bytes[..end - 1], &Limits::DEFAULT).expect("it opens");
        let entry = cut.find("one").expect("it is listed");
        assert_eq!(cut.read(entry.index), Err(EntryError::Truncated));
    }
}

/// Writes `fuzz/corpus/cfb`, which `fuzz_targets/cfb.rs` starts from and
/// `tests/fuzz_seeds.rs` replays: both versions, sectors in their order and in none,
/// each way a chain or a tree is led round, and one file under the tightest cap.
///
/// `cargo test -p tinker-pdf-archive --lib write_the_fuzz_seeds -- --ignored` runs it
/// with those of the other formats.
#[test]
#[ignore = "writes into fuzz/corpus/cfb, which is committed"]
fn write_the_fuzz_seeds() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/cfb");
    std::fs::create_dir_all(&base).expect("the corpus directory");
    let nodes = [
        Node::Storage(
            "__attach_version1.0_#00000000",
            vec![
                stream("__substg1.0_37010102", bytes(4_500, 1)),
                stream("__substg1.0_3707001F", b"n\0a\0m\0e\0".to_vec()),
                Node::Storage("inner", vec![stream("deep", bytes(70, 2))]),
            ],
        ),
        stream("\u{5}SummaryInformation", bytes(300, 3)),
        stream("__properties_version1.0", bytes(130, 4)),
        stream("WordDocument", bytes(5_200, 5)),
    ];
    let [v3, v4, v3_shuffled] = [WRITERS[0], WRITERS[1], WRITERS[2]].map(|w| w.write(&nodes));
    let led = |entry: fn(&Written) -> usize, to: fn(&Written) -> u32| {
        let mut file = WRITERS[0].write(&nodes);
        let (at, to) = (entry(&file), to(&file));
        file.put(at, to);
        file.bytes
    };
    let loops = led(
        |file| file.fat_entry(file.chain("WordDocument")[2]),
        |file| file.chain("WordDocument")[0],
    );
    let crosses = led(
        |file| file.fat_entry(file.chain("__substg1.0_37010102")[0]),
        |file| file.chain("WordDocument")[5],
    );
    let mini_crosses = led(
        |file| file.mini_fat_entry(file.chain("__properties_version1.0")[0]),
        |file| file.chain("\u{5}SummaryInformation")[2],
    );
    let tree_loops = led(|file| file.entry("inner") + 76, |_| 1);
    let directory_loops = led(
        |file| file.fat_entry(file.directory[1]),
        |file| file.directory[0],
    );
    for (name, control, file) in [
        ("version-3", 0xFF, &v3.bytes),
        ("version-4", 0xFF, &v4.bytes),
        ("version-3-shuffled", 0xFF, &v3_shuffled.bytes),
        ("version-3-tight", 0x00, &v3.bytes),
        ("chain-loops", 0xFF, &loops),
        ("chains-cross", 0xFF, &crosses),
        ("mini-chains-cross", 0xFF, &mini_crosses),
        ("tree-loops", 0xFF, &tree_loops),
        ("directory-loops", 0xFF, &directory_loops),
    ] {
        let seed = [&[control][..], file].concat();
        std::fs::write(base.join(name), seed).expect("the corpus directory is there");
    }
}
