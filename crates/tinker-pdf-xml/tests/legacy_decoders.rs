//! The multi-byte decoders held to the Encoding Standard's own test files.
//!
//! `encode_indexes.rs` holds each decoder to its index, by the arithmetic this
//! repository read out of the standard. These are what the standard's tests hold a
//! decoder to, vendored under `data/encoding-tests` (`THIRDPARTY.md`): for
//! Shift_JIS, EUC-KR and Big5 a page of every character the encoding has, in its
//! own bytes, each beside the bytes and the code point it is stated to be, and one
//! of the bytes that are none; for gb18030, and GBK, which is read as it is, a list
//! of byte sequences with what each decodes to, every range of its four-byte
//! characters among them. The files are read here as they were published, a
//! script's lists out of its text.
//!
//! EUC-JP and ISO-2022-JP have no decoder here.

use std::path::Path;

use tinker_pdf_xml::encoding::MultiByte;

fn file(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data/encoding-tests")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn text(name: &str) -> String {
    String::from_utf8(file(name)).expect("a page of the tests is UTF-8")
}

/// `bytes` decoded, with nothing in them an error.
#[track_caller]
fn decoded(encoding: MultiByte, bytes: &[u8]) -> String {
    let (text, errors) = encoding.decode(bytes).expect("it has a decoder");
    assert_eq!(errors, 0, "{encoding:?}: {bytes:02X?} read {text:?}");
    text
}

/// Every `from` and the first `to` after it in `bytes`, what is between them.
fn between<'a>(bytes: &'a [u8], from: &[u8], to: &[u8]) -> Vec<&'a [u8]> {
    let find = |haystack: &[u8], needle: &[u8]| {
        let mut windows = haystack.windows(needle.len());
        windows.position(|window| window == needle)
    };
    let mut found = Vec::new();
    let mut rest = bytes;
    while let Some(at) = find(rest, from) {
        rest = &rest[at + from.len()..];
        let end = find(rest, to).expect("it ends");
        found.push(&rest[..end]);
        rest = &rest[end..];
    }
    found
}

/// One character of a page: the code point it is stated to be, and its bytes, as
/// they are stated and as they stand on the page.
struct Character<'a> {
    code: u32,
    stated: Vec<u8>,
    bytes: &'a [u8],
}

/// The characters of a page: `<span data-cp="4E00" data-bytes="88 EA">`, the bytes
/// themselves, `</span>`.
fn characters(page: &[u8]) -> Vec<Character<'_>> {
    let hex = |text: &str| u32::from_str_radix(text, 16).expect("a number in hexadecimal");
    between(page, b"<span data-cp=\"", b"</span>")
        .into_iter()
        .map(|span| {
            let quote = |from: usize| from + span[from..].iter().position(|&b| b == b'"').unwrap();
            let ascii = |range| std::str::from_utf8(&span[range]).expect("ASCII");
            let code = quote(0);
            let from = code + b"\" data-bytes=\"".len();
            let to = quote(from);
            assert_eq!(ascii(code..from), "\" data-bytes=\"");
            assert_eq!(span[to + 1], b'>');
            Character {
                code: hex(ascii(0..code)),
                stated: ascii(from..to).split(' ').map(|b| hex(b) as u8).collect(),
                bytes: &span[to + 2..],
            }
        })
        .collect()
}

/// **Every character of the three pages decodes to what it is stated to be**, by
/// itself and where it stands, with the whole page read at once.
///
/// The pages are stated in the direction of the encoder, which writes three
/// characters of Shift_JIS in the bytes of others: U+00A5 and U+203E as the ASCII
/// they stand in the place of, and U+2212 as U+FF0D (Encoding Standard §12.3.2). A
/// decoder reads those bytes as the others.
#[test]
fn every_character_of_the_standards_pages_decodes_as_stated() {
    let written_as_another = |encoding, code| match (encoding, code) {
        (MultiByte::ShiftJis, 0xA5) => 0x5C,
        (MultiByte::ShiftJis, 0x203E) => 0x7E,
        (MultiByte::ShiftJis, 0x2212) => 0xFF0D,
        _ => code,
    };
    for (encoding, name, count) in [
        (MultiByte::ShiftJis, "shift_jis/sjis_chars.html", 7_393),
        (MultiByte::EucKr, "euc-kr/euckr_chars.html", 17_048),
        (MultiByte::Big5, "big5/big5_chars.html", 14_651),
        (MultiByte::Big5, "big5/big5_chars_extra.html", 2_472),
    ] {
        let page = file(name);
        let characters = characters(&page);
        assert_eq!(characters.len(), count, "{name}");
        let whole = decoded(encoding, &page);
        let mut rest = whole.as_str();
        for character in characters {
            let code = written_as_another(encoding, character.code);
            let expected = char::from_u32(code).expect("a scalar value").to_string();
            let label = format!("{name}: U+{:04X}", character.code);
            assert_eq!(character.bytes, character.stated, "{label}: its bytes");
            assert_eq!(decoded(encoding, character.bytes), expected, "{label}");
            // In its place among the others, whose bytes end where they should.
            let (_, after) = rest.split_once("data-bytes=\"").expect("the next one");
            let (_, after) = after.split_once("\">").expect("its bytes are stated");
            let (found, after) = after.split_once("</span>").expect("it ends");
            assert_eq!(found, expected, "{label}, in the page");
            rest = after;
        }
    }
}

/// **Every sequence of the three pages of errors decodes as its test expects**: a
/// lead byte with nothing after it, a byte that leads nothing, one that completes
/// nothing, and a pointer the index has nothing at.
#[test]
fn every_error_of_the_standards_pages_decodes_as_expected() {
    for (encoding, page, test) in [
        (
            MultiByte::ShiftJis,
            "shift_jis/sjis_errors.html",
            "shift_jis/sjis-decode-errors.html",
        ),
        (
            MultiByte::EucKr,
            "euc-kr/euckr_errors.html",
            "euc-kr/euckr-decode-errors.html",
        ),
        (
            MultiByte::Big5,
            "big5/big5_errors.html",
            "big5/big5-decode-errors.html",
        ),
    ] {
        let page = file(page);
        let sequences = between(&page, b"<span>", b"</span>");
        let test_text = text(test);
        let expected = between(test_text.as_bytes(), b"nodes[t].textContent, \"", b"\");");
        assert_eq!(sequences.len(), expected.len(), "{test}");
        assert!(sequences.len() >= 6, "{test}: only {}", sequences.len());
        for (bytes, expected) in sequences.into_iter().zip(expected) {
            let (text, errors) = encoding.decode(bytes).expect("it has a decoder");
            let expected = std::str::from_utf8(expected).expect("UTF-8");
            assert_eq!(text, expected, "{test}: {bytes:02X?}");
            assert_eq!(errors, expected.matches('\u{FFFD}').count(), "{test}");
        }
    }
}

/// The characters of a string of JavaScript, `\uXXXX` and `\u{X…}` among them.
fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("\\u") {
        out.push_str(before);
        let (digits, after) = match after.strip_prefix('{') {
            Some(braced) => braced.split_once('}').expect("it is closed"),
            None => after.split_at(4),
        };
        let code = u32::from_str_radix(digits, 16).expect("hexadecimal");
        out.push(char::from_u32(code).expect("a scalar value"));
        rest = after;
    }
    assert!(!rest.contains('\\'), "another escape: {text}");
    out + rest
}

/// A number of JavaScript, in decimal or after `0x`.
fn number(text: &str) -> u32 {
    let text = text.trim();
    match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .unwrap_or_else(|e| panic!("`{text}`: {e}"))
}

fn numbers(list: &str) -> Vec<u32> {
    let items = list
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty());
    items.map(number).collect()
}

/// The two GB encodings, which are read by one decoder (Encoding Standard §10.1.1).
const GB: [MultiByte; 2] = [MultiByte::Gb18030, MultiByte::Gbk];

/// **Every sequence of the gb18030 test decodes as it states**, in GBK too, and so
/// does the first character of every range of its four-byte ones.
#[test]
fn every_sequence_of_the_gb18030_test_decodes_as_stated() {
    let test = text("gb18030/gb18030-decoder.any.js");
    let (calls, _) = test.split_once("let i = 0;").expect("the ranges' loop");
    let mut cases = 0;
    // `decode([0x81, 0x40], "\u4E02", "two bytes 0x81 0x40");`
    for call in calls.split("decode(") {
        let Some(list) = call.trim_start().strip_prefix('[') else {
            continue;
        };
        let (bytes, rest) = list.split_once(']').expect("the list ends");
        let rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        let (expected, _) = rest
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .expect("what it decodes to");
        let bytes: Vec<u8> = numbers(bytes).into_iter().map(|b| b as u8).collect();
        for encoding in GB {
            let (text, _) = encoding.decode(&bytes).expect("it has a decoder");
            assert_eq!(text, unescaped(expected), "{encoding:?}: {bytes:02X?}");
        }
        cases += 1;
    }
    assert_eq!(cases, 68, "the calls of the test");

    let ranges = text("gb18030/ranges.js");
    let mut count = 0;
    // `[7922, "\u2011"],`
    for line in ranges
        .lines()
        .filter_map(|line| line.trim().strip_prefix('['))
    {
        let (pointer, rest) = line.split_once(", \"").expect("a pointer");
        let (first, _) = rest.split_once('"').expect("a character");
        let pointer = number(pointer);
        let bytes = [
            pointer / 12_600 + 0x81,
            pointer % 12_600 / 1_260 + 0x30,
            pointer % 1_260 / 10 + 0x81,
            pointer % 10 + 0x30,
        ]
        .map(|byte| byte as u8);
        for encoding in GB {
            assert_eq!(decoded(encoding, &bytes), unescaped(first), "{pointer}");
        }
        count += 1;
    }
    assert_eq!(count, 207, "the ranges of the test");
}

/// **Every pointer of the GBK test decodes to the code point it has there**, by the
/// arithmetic the test has for its bytes, and as gb18030 too.
#[test]
fn every_pointer_of_the_gbk_test_decodes_as_stated() {
    let test = text("gbk/gbk-decoder.any.js");
    let list = |name: &str| {
        let (_, rest) = test
            .split_once(&format!("const {name} = ["))
            .expect("the list");
        numbers(rest.split_once(']').expect("it ends").0)
    };
    let (pointers, codes) = (list("gbkPointers"), list("codePoints"));
    assert_eq!((pointers.len(), codes.len()), (82, 82));
    for (pointer, code) in pointers.into_iter().zip(codes) {
        let trail = pointer % 190;
        let offset = if trail < 0x3F { 0x40 } else { 0x41 };
        let bytes = [pointer / 190 + 0x81, trail + offset].map(|byte| byte as u8);
        let expected = char::from_u32(code).expect("a scalar value").to_string();
        for encoding in GB {
            assert_eq!(
                decoded(encoding, &bytes),
                expected,
                "{encoding:?}: {pointer}"
            );
        }
    }
}

/// **What implementations have been caught at**: the cases that the standard's
/// `textdecoder-mistakes` and `textdecoder-eof` tests have for these five
/// encodings, of a character that ends too early, an ASCII byte that completes none
/// and is read by itself, and the first and last pointers of gb18030's ranges.
#[test]
fn what_decoders_have_got_wrong_decodes_as_stated() {
    use MultiByte::{Big5, EucKr, Gb18030, ShiftJis};
    let cases: &[(MultiByte, &[u8], &str)] = &[
        // Replacement, and ASCII put back.
        (Big5, &[0x80], "\u{FFFD}"),
        (Big5, &[0x81, 0x40], "\u{FFFD}@"),
        (Big5, &[0x83, 0x5C], "\u{FFFD}\\"),
        (Big5, &[0x87, 0x87, 0x40], "\u{FFFD}@"),
        (Big5, &[0x81, 0x81], "\u{FFFD}"),
        (Gb18030, &[0xA0, 0x30, 0x2B], "\u{FFFD}0+"),
        (Gb18030, &[0x81, 0x31], "\u{FFFD}"),
        (EucKr, &[0x80], "\u{FFFD}"),
        (EucKr, &[0xAD, 0xAD], "\u{FFFD}"),
        (EucKr, &[0x41, 0xC7, 0x41], "A\u{FFFD}A"),
        (ShiftJis, &[0x85, 0x85], "\u{FFFD}"),
        // The end of the bytes inside a character, and what is no trail.
        (Gb18030, &[0xFE], "\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39], "\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39, 0xFE], "\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39, 0xFE, 0x39], "\u{FFFD}"),
        (Gb18030, &[0xFF], "\u{FFFD}"),
        (Gb18030, &[0xFE, 0xFF], "\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39, 0xFF], "\u{FFFD}9\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39, 0xFE, 0x40], "\u{FFFD}9\u{FA0C}"),
        (Gb18030, &[0x81], "\u{FFFD}"),
        (Gb18030, &[0x81, 0x3A], "\u{FFFD}:"),
        (Gb18030, &[0x81, 0x3A, 0x81], "\u{FFFD}:\u{FFFD}"),
        (Big5, &[0x87, 0x3A], "\u{FFFD}:"),
        (Big5, &[0x87, 0x3A, 0x87], "\u{FFFD}:\u{FFFD}"),
        (ShiftJis, &[0x81, 0x3A], "\u{FFFD}:"),
        (ShiftJis, &[0x81, 0x3A, 0x81], "\u{FFFD}:\u{FFFD}"),
        (EucKr, &[0x81, 0x3A], "\u{FFFD}:"),
        (EucKr, &[0x81, 0x3A, 0x81], "\u{FFFD}:\u{FFFD}"),
        // gb18030's pointers at the ends of its ranges.
        (Gb18030, &[0x84, 0x31, 0xA4, 0x36], "\u{FFFC}"),
        (Gb18030, &[0x84, 0x31, 0xA4, 0x37], "\u{FFFD}"),
        (Gb18030, &[0x84, 0x31, 0xA4, 0x38], "\u{FFFE}"),
        (Gb18030, &[0x84, 0x31, 0xA4, 0x39], "\u{FFFF}"),
        (Gb18030, &[0x84, 0x31, 0xA5, 0x30], "\u{FFFD}"),
        (Gb18030, &[0x8F, 0x39, 0xFE, 0x39], "\u{FFFD}"),
        (Gb18030, &[0x90, 0x30, 0x81, 0x30], "\u{10000}"),
        (Gb18030, &[0x90, 0x30, 0x81, 0x31], "\u{10001}"),
        (Gb18030, &[0xE3, 0x32, 0x9A, 0x35], "\u{10FFFF}"),
        (Gb18030, &[0xE3, 0x32, 0x9A, 0x36], "\u{FFFD}"),
        (Gb18030, &[0xE3, 0x32, 0x9A, 0x37], "\u{FFFD}"),
        (Gb18030, &[0xFF, 0x39, 0xFE, 0x39], "\u{FFFD}9\u{FFFD}"),
        (Gb18030, &[0xFE, 0x40, 0xFE, 0x39], "\u{FA0C}\u{FFFD}"),
        (Gb18030, &[0xFE, 0x39, 0xFF, 0x39], "\u{FFFD}9\u{FFFD}9"),
        (Gb18030, &[0xA8, 0xBB], "\u{251}"),
        (Gb18030, &[0xA8, 0xBC], "\u{1E3F}"),
        (Gb18030, &[0xA8, 0xBD], "\u{144}"),
        (Gb18030, &[0x81, 0x82], "\u{4E97}"),
        // A character of each of the rest, and those the pages state otherwise.
        (Big5, &[0xFE, 0x40], "\u{9442}"),
        (ShiftJis, &[0x81, 0x87], "\u{221E}"),
        (EucKr, &[0x81, 0x41], "\u{AC02}"),
        (ShiftJis, &[0x5C, 0x7E], "\\~"),
        (ShiftJis, &[0x81, 0x7C], "\u{FF0D}"),
    ];
    for &(encoding, bytes, expected) in cases {
        let also = (encoding == Gb18030).then_some(MultiByte::Gbk);
        for encoding in std::iter::once(encoding).chain(also) {
            let (text, _) = encoding.decode(bytes).expect("it has a decoder");
            assert_eq!(text, expected, "{encoding:?}: {bytes:02X?}");
        }
    }
    // Each has ASCII in it, a control of it as well.
    for encoding in [Gb18030, MultiByte::Gbk, Big5, ShiftJis, EucKr] {
        for byte in [0x00, 0x1A, 0x1C, 0x42, 0x7F] {
            let expected = char::from(byte).to_string();
            assert_eq!(decoded(encoding, &[byte]), expected, "{encoding:?}: {byte}");
        }
    }
}
