//! The single-byte encoders held to the published indexes
//! (`docs/design/layout-text.md`, *Encodings*; ROADMAP row FT-19).
//!
//! Each vendored `index-*.txt` is read here, by the test, from the file the
//! WHATWG publishes — not from the tables `build.rs` compiled from it, which
//! are what is under test — and every encoding the crate names is held to
//! the Encoding Standard's §9 single-byte encoder over it: an ASCII code point
//! is its own byte; any other is the index pointer for it — the first
//! pointer the index maps to it — plus 0x80, the arithmetic
//! `SingleByte::char` decodes by; and a code point no pointer maps is
//! unencodable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tinker_pdf_xml::encoding::SingleByte;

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
/// between; each code point with the first pointer that maps to it.
fn read_index(path: &Path) -> BTreeMap<u32, u32> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut first: BTreeMap<u32, u32> = BTreeMap::new();
    let mut rows = 0;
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
        assert!(pointer < 128, "{}: pointer {pointer}", path.display());
        let kept = first.entry(code).or_insert(pointer);
        *kept = (*kept).min(pointer);
        rows += 1;
    }
    assert!(rows >= 80, "{}: {rows} rows", path.display());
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
