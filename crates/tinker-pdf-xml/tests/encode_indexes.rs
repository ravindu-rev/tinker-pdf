//! The encoders and the multi-byte decoders held to the published indexes
//! (`docs/design/layout-text.md`, *Encodings*).
//!
//! Each vendored `index-*.txt` is read here, by the test, from the file the
//! WHATWG publishes — not from the tables `build.rs` compiled from it, which
//! are what is under test — and every encoding the crate names is held to the
//! Encoding Standard's encoder over it. A single-byte encoding (§9) gives an
//! ASCII code point its own byte; any other the index pointer for it — the
//! first pointer the index maps to it — plus 0x80, the arithmetic
//! `SingleByte::char` decodes by; and a code point no pointer maps is
//! unencodable. A multi-byte one (§10 to §13) gives an ASCII code point its
//! own byte, any other the bytes its pointer makes by that encoding's
//! arithmetic, the pointer the one §5 says the encoder takes, with the code
//! points the encoder names itself. Its decoder goes from two bytes to the
//! pointer they are, and to the code point the index has there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tinker_pdf_xml::encoding::{MultiByte, SingleByte};

/// The vendored indexes.
fn indexes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join("encoding-indexes")
}

/// The index a single-byte encoding is defined over: the file the standard
/// names for it, ISO-8859-8-I sharing ISO-8859-8's (§9).
fn index_of(encoding: SingleByte) -> PathBuf {
    let name = match encoding.name() {
        "ISO-8859-8-I" => "ISO-8859-8",
        other => other,
    };
    indexes().join(format!("index-{}.txt", name.to_ascii_lowercase()))
}

/// An index file as the standard publishes it: lines of a pointer, a tab and
/// a code point in hexadecimal after `0x`, with `#` comments and blank lines
/// between, as `(pointer, code point)` rows in the file's order.
fn read_rows(path: &Path) -> Vec<(u32, u32)> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let pointer: u32 = fields
            .next()
            .and_then(|p| p.trim().parse().ok())
            .unwrap_or_else(|| panic!("{}: `{line}` has no pointer", path.display()));
        let code = fields
            .next()
            .and_then(|c| c.trim().strip_prefix("0x"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .unwrap_or_else(|| panic!("{}: `{line}` has no code point", path.display()));
        rows.push((pointer, code));
    }
    rows
}

/// A single-byte index, each code point with the first pointer that maps to
/// it.
fn read_index(path: &Path) -> BTreeMap<u32, u32> {
    let rows = read_rows(path);
    assert!(rows.len() >= 80, "{}: {} rows", path.display(), rows.len());
    let mut first: BTreeMap<u32, u32> = BTreeMap::new();
    for (pointer, code) in rows {
        assert!(pointer < 128, "{}: pointer {pointer}", path.display());
        let kept = first.entry(code).or_insert(pointer);
        *kept = (*kept).min(pointer);
    }
    first
}

/// **Every single-byte index encodes as published.** For each of the
/// twenty-eight single-byte encodings, its index read here: every code point
/// the index maps encodes to the byte its first pointer names, the pointer
/// plus 0x80, and that byte decodes back to it; every ASCII code point
/// encodes to itself; and every other code point below U+10000, and a few
/// past it, is reported unencodable.
#[test]
fn every_single_byte_index_encodes_as_published() {
    assert_eq!(SingleByte::ALL.len(), 28);
    for encoding in SingleByte::ALL {
        let index = read_index(&index_of(encoding));
        for (&code, &pointer) in &index {
            let c = char::from_u32(code).expect("an index maps scalar values");
            let byte = u8::try_from(pointer + 0x80).expect("a pointer below 128");
            assert_eq!(
                encoding.encode(c),
                Some(byte),
                "{}: U+{code:04X} is pointer {pointer}",
                encoding.name()
            );
            assert_eq!(encoding.char(byte), Some(c), "{}", encoding.name());
        }
        for code in 0..0x80u32 {
            let c = char::from_u32(code).expect("ASCII");
            assert_eq!(
                encoding.encode(c),
                u8::try_from(code).ok(),
                "{}: ASCII",
                encoding.name()
            );
        }
        let unmapped = (0x80..0x1_0000u32)
            .chain([0x1_0000, 0x1_F600, 0x2_0000, 0x10_FFFF])
            .filter(|code| !index.contains_key(code))
            .filter_map(char::from_u32);
        let mut lacked = 0usize;
        for c in unmapped {
            assert_eq!(
                encoding.encode(c),
                None,
                "{}: U+{:04X} is in no pointer",
                encoding.name(),
                u32::from(c)
            );
            lacked += 1;
        }
        assert!(lacked > 60_000, "{}: {lacked}", encoding.name());
    }
}

/// The rows of one of the standard's multi-byte indexes, held to be as many
/// as the published file has.
fn multi_byte_rows(name: &str, count: usize) -> Vec<(u32, u32)> {
    let rows = read_rows(&indexes().join(format!("index-{name}.txt")));
    assert_eq!(rows.len(), count, "index-{name}.txt");
    rows
}

/// §5's *index pointer* of every code point `rows` map: the first pointer that
/// maps to it.
fn index_pointers(rows: impl IntoIterator<Item = (u32, u32)>) -> BTreeMap<u32, u32> {
    let mut pointers = BTreeMap::new();
    for (pointer, code) in rows {
        let kept = pointers.entry(code).or_insert(pointer);
        *kept = pointer.min(*kept);
    }
    pointers
}

/// The code points each index of the standard's gives an encoder, each with
/// the pointer §5 has the encoder take.
struct Pointers {
    gb18030: BTreeMap<u32, u32>,
    ranges: Vec<(u32, u32)>,
    big5: BTreeMap<u32, u32>,
    jis0208: BTreeMap<u32, u32>,
    shift_jis: BTreeMap<u32, u32>,
    jis0212: BTreeMap<u32, u32>,
    katakana: Vec<(u32, u32)>,
    euc_kr: BTreeMap<u32, u32>,
}

impl Pointers {
    fn read() -> Pointers {
        let jis0208 = multi_byte_rows("jis0208", 7_724);
        // *Index Big5 pointer*: the index without the pointers below
        // (0xA1 - 0x81) x 157, the last pointer of six code points and the
        // first of the rest.
        let big5: Vec<(u32, u32)> = multi_byte_rows("big5", 18_590)
            .into_iter()
            .filter(|&(pointer, _)| pointer >= 32 * 157)
            .collect();
        let mut big5_pointers = index_pointers(big5.iter().copied());
        for last in [0x2550, 0x255E, 0x2561, 0x256A, 0x5341, 0x5345] {
            let pointer = big5
                .iter()
                .filter(|&&(_, code)| code == last)
                .map(|&(pointer, _)| pointer)
                .max()
                .expect("the index maps it");
            assert!(big5_pointers.insert(last, pointer) < Some(pointer), "twice");
        }
        Pointers {
            gb18030: index_pointers(multi_byte_rows("gb18030", 23_940)),
            ranges: multi_byte_rows("gb18030-ranges", 207),
            big5: big5_pointers,
            // *Index Shift_JIS pointer*: index jis0208 without the pointers
            // 8272 to 8835.
            shift_jis: index_pointers(
                jis0208
                    .iter()
                    .copied()
                    .filter(|(pointer, _)| !(8272..=8835).contains(pointer)),
            ),
            jis0208: index_pointers(jis0208),
            jis0212: index_pointers(multi_byte_rows("jis0212", 6_067)),
            katakana: multi_byte_rows("iso-2022-jp-katakana", 63),
            euc_kr: index_pointers(multi_byte_rows("euc-kr", 17_048)),
        }
    }

    /// The bytes the standard's encoder for `encoding` gives a code point past
    /// ASCII by itself, or `None` where it gives an error.
    fn bytes(&self, encoding: MultiByte, code: u32) -> Option<Vec<u8>> {
        let byte = |value: u32| u8::try_from(value).expect("a byte");
        let two = |lead: u32, trail: u32| Some(vec![byte(lead), byte(trail)]);
        // The minus sign the Japanese encoders write as the full-width hyphen.
        let japanese = if code == 0x2212 { 0xFF0D } else { code };
        let half_width = (0xFF61..=0xFF9F).contains(&code);
        match encoding {
            MultiByte::Gbk | MultiByte::Gb18030 => {
                if code == 0xE5E5 {
                    return None;
                }
                if encoding == MultiByte::Gbk && code == 0x20AC {
                    return Some(vec![0x80]);
                }
                // §10.2's table, written out.
                if let Some(bytes) = match code {
                    0xE78D..=0xE793 => Some(vec![0xA6, byte(0xD9 + code - 0xE78D)]),
                    0xE794 => Some(vec![0xA6, 0xEC]),
                    0xE795 => Some(vec![0xA6, 0xED]),
                    0xE796 => Some(vec![0xA6, 0xF3]),
                    0xE81E => Some(vec![0xFE, 0x59]),
                    0xE826 => Some(vec![0xFE, 0x61]),
                    0xE82B => Some(vec![0xFE, 0x66]),
                    0xE82C => Some(vec![0xFE, 0x67]),
                    0xE832 => Some(vec![0xFE, 0x6D]),
                    0xE843 => Some(vec![0xFE, 0x7E]),
                    0xE854 => Some(vec![0xFE, 0x90]),
                    0xE864 => Some(vec![0xFE, 0xA0]),
                    _ => None,
                } {
                    return Some(bytes);
                }
                if let Some(pointer) = self.gb18030.get(&code) {
                    let trail = pointer % 190;
                    let offset = if trail < 0x3F { 0x40 } else { 0x41 };
                    return two(pointer / 190 + 0x81, trail + offset);
                }
                if encoding == MultiByte::Gbk {
                    return None;
                }
                let pointer = if code == 0xE7C7 {
                    7457
                } else {
                    let (pointer, start) = self
                        .ranges
                        .iter()
                        .rev()
                        .find(|&&(_, start)| start <= code)
                        .expect("a range starts at U+0080");
                    pointer + code - start
                };
                let (first, rest) = (pointer / (10 * 126 * 10), pointer % (10 * 126 * 10));
                let (second, rest) = (rest / (10 * 126), rest % (10 * 126));
                Some(vec![
                    byte(first + 0x81),
                    byte(second + 0x30),
                    byte(rest / 10 + 0x81),
                    byte(rest % 10 + 0x30),
                ])
            }
            MultiByte::Big5 => {
                let pointer = self.big5.get(&code)?;
                let trail = pointer % 157;
                let offset = if trail < 0x3F { 0x40 } else { 0x62 };
                two(pointer / 157 + 0x81, trail + offset)
            }
            MultiByte::EucJp => match code {
                0xA5 => Some(vec![0x5C]),
                0x203E => Some(vec![0x7E]),
                _ if half_width => two(0x8E, code - 0xFF61 + 0xA1),
                _ => {
                    let pointer = self.jis0208.get(&japanese)?;
                    two(pointer / 94 + 0xA1, pointer % 94 + 0xA1)
                }
            },
            // Each character by itself, so its set's escape sequence before it
            // and ASCII's after it.
            MultiByte::Iso2022Jp => match code {
                0xA5 => Some(b"\x1B(J\x5C\x1B(B".to_vec()),
                0x203E => Some(b"\x1B(J\x7E\x1B(B".to_vec()),
                _ => {
                    let code = if half_width {
                        self.katakana
                            .iter()
                            .find(|&&(pointer, _)| pointer == code - 0xFF61)
                            .map(|&(_, full_width)| full_width)
                            .expect("the index maps all 63")
                    } else {
                        japanese
                    };
                    let pointer = self.jis0208.get(&code)?;
                    let mut out = b"\x1B$B".to_vec();
                    out.push(byte(pointer / 94 + 0x21));
                    out.push(byte(pointer % 94 + 0x21));
                    out.extend(b"\x1B(B");
                    Some(out)
                }
            },
            MultiByte::ShiftJis => match code {
                0x80 => Some(vec![0x80]),
                0xA5 => Some(vec![0x5C]),
                0x203E => Some(vec![0x7E]),
                _ if half_width => Some(vec![byte(code - 0xFF61 + 0xA1)]),
                _ => {
                    let pointer = self.shift_jis.get(&japanese)?;
                    let (lead, trail) = (pointer / 188, pointer % 188);
                    two(
                        lead + if lead < 0x1F { 0x81 } else { 0xC1 },
                        trail + if trail < 0x3F { 0x40 } else { 0x41 },
                    )
                }
            },
            MultiByte::EucKr => {
                let pointer = self.euc_kr.get(&code)?;
                two(pointer / 190 + 0x81, pointer % 190 + 0x41)
            }
            _ => panic!("{encoding:?} is an encoding this test does not hold"),
        }
    }
}

/// **Every multi-byte index encodes as published.** For each of the seven
/// multi-byte encodings, the standard's indexes read here: every code point of
/// planes 0 and 2, where every index's are, and the ends of the other planes
/// encodes to the bytes its pointer makes by that encoding's arithmetic, the
/// escape sequences of ISO-2022-JP included, or is a `?` counted as lacked
/// where the encoder gives an error; `holds` answers the same; and every ASCII
/// code point is itself. So every code point an index maps is held, each to
/// the pointer its encoder takes: Shift_JIS's and Big5's own rules included.
/// Index jis0212 is EUC-JP's decoder's alone, so a code point only it maps is
/// one the encoder lacks.
#[test]
fn every_multi_byte_index_encodes_as_published() {
    let pointers = Pointers::read();
    let planes = (0..0x1_0000u32)
        .chain(0x2_0000..0x3_0000)
        .chain((1..=0x10u32).flat_map(|plane| [plane << 16, (plane << 16) | 0xFFFF]))
        .filter_map(char::from_u32);
    let mut held = BTreeMap::new();
    for c in planes {
        let code = u32::from(c);
        for encoding in MultiByte::ALL {
            let want = if c.is_ascii() {
                // Shift out, shift in and escape are ISO-2022-JP's own.
                let own = encoding == MultiByte::Iso2022Jp && matches!(code, 0x0E | 0x0F | 0x1B);
                (!own).then(|| vec![u8::try_from(code).expect("ASCII")])
            } else {
                pointers.bytes(encoding, code)
            };
            let (bytes, lacked) = encoding.encode(c.encode_utf8(&mut [0; 4]));
            assert_eq!(
                (bytes, lacked),
                match &want {
                    Some(bytes) => (bytes.clone(), 0),
                    None => (b"?".to_vec(), 1),
                },
                "{}: U+{code:04X}",
                encoding.name()
            );
            assert_eq!(
                encoding.holds(c),
                want.is_some(),
                "{}: U+{code:04X}",
                encoding.name()
            );
            if want.is_some() {
                *held.entry(encoding.name()).or_insert(0usize) += 1;
            }
        }
    }

    // What the indexes map is what the encoders wrote: each index's code
    // points and the ones the encoder names itself.
    let past = |map: &BTreeMap<u32, u32>, also: &[u32]| {
        128 + map.len() + also.iter().filter(|code| !map.contains_key(code)).count()
    };
    let half_width: Vec<u32> = (0xFF61..=0xFF9F).collect();
    let own = |more: &[u32]| [&half_width[..], &[0xA5, 0x203E, 0x2212], more].concat();
    assert_eq!(held["Big5"], past(&pointers.big5, &[]));
    assert_eq!(held["EUC-KR"], past(&pointers.euc_kr, &[]));
    assert_eq!(held["EUC-JP"], past(&pointers.jis0208, &own(&[])));
    assert_eq!(held["ISO-2022-JP"], past(&pointers.jis0208, &own(&[])) - 3);
    assert_eq!(held["Shift_JIS"], past(&pointers.shift_jis, &own(&[0x80])));

    let only: Vec<u32> = pointers
        .jis0212
        .keys()
        .copied()
        .filter(|code| !pointers.jis0208.contains_key(code))
        .collect();
    assert!(only.len() > 5_000, "{}", only.len());
    for code in only {
        let c = char::from_u32(code).expect("an index maps scalar values");
        assert!(!MultiByte::EucJp.holds(c), "U+{code:04X}");
    }
}

/// **Every multi-byte index decodes as published.** For each of the five
/// multi-byte encodings that decode, every byte past ASCII by itself and before
/// every other byte, against the standard's decoder over the index read here:
/// the code point of the pointer the two make, a byte that is a character by
/// itself, and otherwise a U+FFFD, after which an ASCII byte is itself. So every
/// row of each index is read, as the code point it has.
#[test]
fn every_multi_byte_index_decodes_as_published() {
    let code = |code: u32| char::from_u32(code).expect("an index maps scalar values");
    let rows = |name: &str, count| -> BTreeMap<u32, char> {
        let rows = multi_byte_rows(name, count).into_iter();
        rows.map(|(pointer, of)| (pointer, code(of))).collect()
    };
    let gb18030 = rows("gb18030", 23_940);
    let big5 = rows("big5", 18_590);
    let jis0208 = rows("jis0208", 7_724);
    let euc_kr = rows("euc-kr", 17_048);
    for (encoding, index) in [
        (MultiByte::Gbk, &gb18030),
        (MultiByte::Gb18030, &gb18030),
        (MultiByte::Big5, &big5),
        (MultiByte::ShiftJis, &jis0208),
        (MultiByte::EucKr, &euc_kr),
    ] {
        let is_gb = matches!(encoding, MultiByte::Gbk | MultiByte::Gb18030);
        let mut read = std::collections::BTreeSet::new();
        for lead in 0x80..=0xFFu8 {
            let first = u32::from(lead);
            // What the byte is by itself, and whether it begins two bytes.
            let (alone, is_lead) = match encoding {
                MultiByte::ShiftJis => match first {
                    0x80 => (Some('\u{80}'), false),
                    0xA1..=0xDF => (Some(code(0xFF61 - 0xA1 + first)), false),
                    _ => (None, matches!(first, 0x81..=0x9F | 0xE0..=0xFC)),
                },
                _ if is_gb && first == 0x80 => (Some('\u{20AC}'), false),
                _ => (None, matches!(first, 0x81..=0xFE)),
            };
            let one = alone.unwrap_or('\u{FFFD}').to_string();
            let errors = usize::from(alone.is_none());
            assert_eq!(encoding.decode(&[lead]), Some((one.clone(), errors)));

            for trail in 0..=0xFFu8 {
                let bytes = [lead, trail];
                let second = u32::from(trail);
                // Four bytes of gb18030 begin so.
                if is_gb && is_lead && trail.is_ascii_digit() {
                    continue;
                }
                let pointer = is_lead.then(|| match encoding {
                    MultiByte::Big5 => {
                        let offset = if second < 0x7F { 0x40 } else { 0x62 };
                        matches!(second, 0x40..=0x7E | 0xA1..=0xFE)
                            .then(|| (first - 0x81) * 157 + second - offset)
                    }
                    MultiByte::EucKr => {
                        matches!(second, 0x41..=0xFE).then(|| (first - 0x81) * 190 + second - 0x41)
                    }
                    MultiByte::ShiftJis => {
                        let offset = if second < 0x7F { 0x40 } else { 0x41 };
                        let lead_offset = if first < 0xA0 { 0x81 } else { 0xC1 };
                        matches!(second, 0x40..=0x7E | 0x80..=0xFC)
                            .then(|| (first - lead_offset) * 188 + second - offset)
                    }
                    _ => {
                        let offset = if second < 0x7F { 0x40 } else { 0x41 };
                        matches!(second, 0x40..=0x7E | 0x80..=0xFE)
                            .then(|| (first - 0x81) * 190 + second - offset)
                    }
                });
                let pointer = pointer.flatten();
                let two = match (encoding, pointer) {
                    (MultiByte::Big5, Some(1133)) => Some("\u{CA}\u{304}".to_owned()),
                    (MultiByte::Big5, Some(1135)) => Some("\u{CA}\u{30C}".to_owned()),
                    (MultiByte::Big5, Some(1164)) => Some("\u{EA}\u{304}".to_owned()),
                    (MultiByte::Big5, Some(1166)) => Some("\u{EA}\u{30C}".to_owned()),
                    (MultiByte::ShiftJis, Some(pointer @ 8836..=10_715)) => {
                        Some(code(0xE000 - 8836 + pointer).to_string())
                    }
                    (_, pointer) => pointer
                        .and_then(|pointer| index.get(&pointer))
                        .map(ToString::to_string),
                };
                if let (Some(pointer), Some(_)) = (pointer, &two) {
                    read.insert(pointer);
                }
                let want = match two {
                    Some(two) => (two, 0),
                    None if is_lead && !trail.is_ascii() => ("\u{FFFD}".to_owned(), 1),
                    // The two by themselves.
                    None => {
                        let (after, more) = encoding.decode(&[trail]).expect("it decodes");
                        (format!("{one}{after}"), errors + more)
                    }
                };
                assert_eq!(
                    encoding.decode(&bytes),
                    Some(want),
                    "{encoding:?} {bytes:X?}"
                );
            }
        }
        // The rows of index jis0208 past where two bytes of Shift_JIS reach are
        // EUC-JP's alone; every other index is read whole.
        let last = if encoding == MultiByte::ShiftJis {
            8835
        } else {
            u32::MAX
        };
        for pointer in index.keys().filter(|pointer| **pointer <= last) {
            assert!(read.contains(pointer), "{encoding:?}: pointer {pointer}");
        }
    }
}

/// **gb18030's four bytes decode as its ranges are published**: every pointer of
/// plane 0, and in the planes past it the ends of each and one in a thousand,
/// against §5's *index gb18030 ranges code point* over the file read here.
#[test]
fn every_range_of_gb18030_decodes_as_published() {
    let ranges = multi_byte_rows("gb18030-ranges", 207);
    let planes = (0..=0x10u32).flat_map(|plane| {
        let start = 189_000 + (plane << 16);
        [start - 1, start]
    });
    let past = planes.chain((188_990..1_237_700).step_by(997));
    for pointer in (0..39_430u32).chain(past) {
        let byte = |value: u32| u8::try_from(value).expect("a byte");
        let bytes = [
            byte(pointer / 12_600 + 0x81),
            byte(pointer / 1_260 % 10 + 0x30),
            byte(pointer / 10 % 126 + 0x81),
            byte(pointer % 10 + 0x30),
        ];
        let is_none = matches!(pointer, 39_420..=188_999) || pointer > 1_237_575;
        let want = (!is_none).then(|| {
            let row = ranges.iter().rev().find(|(start, _)| *start <= pointer);
            let &(start, code) = row.expect("a range starts at pointer 0");
            let code = if pointer == 7457 {
                0xE7C7
            } else {
                code + pointer - start
            };
            char::from_u32(code).expect("a range maps scalar values")
        });
        let read = (want.unwrap_or('\u{FFFD}').to_string(), usize::from(is_none));
        for encoding in [MultiByte::Gbk, MultiByte::Gb18030] {
            let decoded = encoding.decode(&bytes);
            assert_eq!(
                decoded.as_ref(),
                Some(&read),
                "{encoding:?}: pointer {pointer}"
            );
        }
    }
}
