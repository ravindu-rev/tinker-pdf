//! The parts of RFC 7932 that are *transcribed* rather than implemented.
//!
//! A decoder can be tested by decoding things, and `tests/brotli_vectors.rs`
//! does that. What decoding cannot test is a table that was copied out of a
//! specification and copied slightly wrong — a single mistyped byte in the
//! 122 KiB dictionary breaks exactly the streams that reference that word and
//! nothing else, which is a bug that ships.
//!
//! RFC 7932 anticipated that and publishes a CRC-32 for four of its tables.
//! Every one of them is checked here against the crate's own `crc32`, so the
//! specification is the thing that says whether the transcription is right.

use super::{
    alphabet_bits, apply_transform, inverse_move_to_front, PrefixCode, DICTIONARY, DOFFSET, NDBITS,
    TRANSFORMS,
};
use crate::{crc32, Limits, Tail, Warning, Warnings};

// ---- the transcribed tables, against the RFC's own check values -------------

/// **Appendix A's dictionary is the dictionary, to the byte.**
///
/// The RFC states the length and the CRC-32 in the sentence that introduces
/// the hexadecimal dump, which makes this the strongest check available on a
/// vendored blob: not "it is 122 784 bytes long" but "it is *these* 122 784
/// bytes".
#[test]
fn the_dictionary_matches_the_published_crc32() {
    assert_eq!(DICTIONARY.len(), 122_784, "Appendix A's stated length");
    assert_eq!(
        crc32(DICTIONARY),
        0x5136_cb04,
        "Appendix A's stated CRC-32 of the DICT array"
    );
}

/// **§8's `DOFFSET` recursion lands exactly on the end of the dictionary.**
///
/// `DICTSIZE = DOFFSET[24] + 24 * NWORDS[24]`, and the recursion is driven by
/// `NDBITS`, so a mistyped bit depth would put every word of every longer
/// length at the wrong offset. That the arithmetic ends on the last byte of
/// the blob is the check that the two agree.
#[test]
fn the_offset_recursion_ends_at_the_end_of_the_dictionary() {
    let words = 1usize << NDBITS[24];
    assert_eq!(DOFFSET[24] as usize + 24 * words, DICTIONARY.len());
    // §8: `NWORDS[length] = 0 (if length < 4)`, which the bit-depth array
    // spells as a zero for each of the first four lengths.
    assert!(
        NDBITS.iter().take(4).all(|&bits| bits == 0),
        "no dictionary words shorter than four"
    );
}

/// **Appendix B's 121 transformations, re-encoded the way Appendix B says.**
///
/// "each transform is the prefix sequence of bytes plus a terminating zero
/// byte, a single-byte value identifying the transform, and the suffix
/// sequence of bytes plus a terminating zero" — 648 bytes, CRC-32 0x3d965f81.
/// This rebuilds that sequence from the table the decoder actually reads, so
/// a wrong prefix, a wrong suffix and a wrong elementary transform are all
/// caught, and by the specification rather than by a font.
#[test]
fn the_transform_table_matches_the_published_crc32() {
    let mut encoded = Vec::new();
    for (prefix, elementary, suffix) in TRANSFORMS {
        encoded.extend_from_slice(prefix);
        encoded.push(0);
        encoded.push(elementary);
        encoded.extend_from_slice(suffix);
        encoded.push(0);
    }
    assert_eq!(encoded.len(), 648, "Appendix B's stated length");
    assert_eq!(crc32(&encoded), 0x3d96_5f81, "Appendix B's stated CRC-32");
}

/// **§7.1's three context lookups, against the CRC-32 table §7.1 prints.**
///
/// The context tables decide *which prefix code* reads the next literal. A
/// wrong entry does not corrupt one byte; it picks the wrong tree and the rest
/// of the meta-block decodes to noise, so this is worth pinning exactly.
#[test]
fn the_context_tables_match_their_published_crc32s() {
    for (name, table, want) in [
        ("Lut0", &super::LUT0, 0x8e91_efb7u32),
        ("Lut1", &super::LUT1, 0xd01a_32f4),
        ("Lut2", &super::LUT2, 0x0dd7_a0d6),
    ] {
        assert_eq!(table.len(), 256, "{name} is 256 bytes");
        assert_eq!(crc32(table.as_slice()), want, "{name}'s published CRC-32");
    }
}

// ---- the pieces the tables feed ---------------------------------------------

/// **§3.4's `ALPHABET_BITS` is the width that holds the largest symbol.**
///
/// Named here because the off-by-one is invisible: 256 needs eight bits and
/// 257 needs nine, and a decoder that computed `ceil(log2(size))` naively
/// reads one bit too many for every power of two — which is every literal
/// alphabet there is.
#[test]
fn alphabet_bits_is_the_width_of_the_largest_symbol() {
    assert_eq!(alphabet_bits(256), 8, "literals: symbols 0..=255");
    assert_eq!(alphabet_bits(704), 10, "insert-and-copy: symbols 0..=703");
    assert_eq!(alphabet_bits(26), 5, "block counts: symbols 0..=25");
    assert_eq!(alphabet_bits(2), 1);
    assert_eq!(alphabet_bits(1), 0, "one symbol needs no bits to name");
}

/// **§7.3's inverse move-to-front, on the example its own C code implies.**
#[test]
fn inverse_move_to_front_moves_the_named_value_to_the_front() {
    let mut values = vec![0u8, 1, 2, 0];
    inverse_move_to_front(&mut values);
    // 0 -> 0 (list unchanged), 1 -> 1 (list becomes 1,0,2,...),
    // 2 -> 2 (list becomes 2,1,0,...), 0 -> 2 (the front is now 2).
    assert_eq!(values, vec![0, 1, 2, 2]);
}

/// **§8's elementary transforms, one assertion each for the tricky three.**
///
/// `FermentFirst` and `FermentAll` are the only two that *modify* bytes, and
/// the C in §8 is written for UTF-8: an ASCII letter flips bit 5, a two-byte
/// lead flips bit 5 of the **following** byte, and a three-byte lead flips
/// bit 2 of the byte after that. A decoder that upper-cased ASCII and
/// stopped would pass every English test and mangle every other language.
#[test]
fn the_elementary_transforms_follow_section_8s_c_code() {
    // Transform 0 is Identity with no prefix or suffix.
    assert_eq!(apply_transform(b"word", 0), b"word");
    // Transform 9 is FermentFirst with no affixes: the first letter cases up.
    assert_eq!(apply_transform(b"word", 9), b"Word");
    // Transform 44 is FermentAll: every ASCII letter.
    assert_eq!(apply_transform(b"word", 44), b"WORD");
    // Transform 5 is Identity with the suffix " the ".
    assert_eq!(apply_transform(b"of", 5), b"of the ");
    // Transform 3 is OmitFirst1, 12 is OmitLast1.
    assert_eq!(apply_transform(b"word", 3), b"ord");
    assert_eq!(apply_transform(b"word", 12), b"wor");
    // Omitting more than there is leaves nothing, rather than underflowing.
    // 54 is OmitFirst9 and 64 is OmitLast9, which are the two the decoder can
    // be handed for a four-byte word — and an empty result is precisely the
    // case the command loop has to notice, since it produces no output.
    assert_eq!(apply_transform(b"ab", 54), b"", "OmitFirst9 of two bytes");
    assert_eq!(apply_transform(b"ab", 64), b"", "OmitLast9 of two bytes");
    // Two-byte UTF-8: FermentFirst flips bit 5 of the continuation byte, so
    // U+00E9 (0xC3 0xA9) becomes U+00C9 (0xC3 0x89).
    assert_eq!(apply_transform(b"\xC3\xA9x", 9), b"\xC3\x89x");
    // Three-byte UTF-8: bit 2 of the third byte.
    assert_eq!(apply_transform(b"\xE0\xA4\xAA", 9), b"\xE0\xA4\xAF");
}

/// **A prefix code that is not exactly full is refused, both ways.**
///
/// §3.5 states the rule as `sum(32768 >> length) == 32768`. Under-full leaves
/// bit patterns that decode to nothing, over-full gives two symbols the same
/// code; a decoder that accepted either would produce output from a stream no
/// encoder could have written.
#[test]
fn a_prefix_code_must_be_exactly_full() {
    // 1, 2, 2 is full.
    assert!(PrefixCode::from_lengths(&[1, 2, 2]).is_ok());
    // 1, 2 leaves a quarter of the space unreachable.
    assert!(PrefixCode::from_lengths(&[1, 2]).is_err(), "under-full");
    // 1, 1, 1 asks for three of two places.
    assert!(PrefixCode::from_lengths(&[1, 1, 1]).is_err(), "over-full");
    // No symbols at all is not a code.
    assert!(PrefixCode::from_lengths(&[0, 0]).is_err());
}

/// **The dictionary is reachable, and the words at its edges are words.**
///
/// A smoke test on the offset arithmetic rather than on the decoder: length 4
/// index 0 is the first word in the blob, and the RFC's own hexadecimal dump
/// opens with it.
#[test]
fn the_first_dictionary_words_are_where_the_offsets_say() {
    let four = DOFFSET[4] as usize;
    assert_eq!(
        &DICTIONARY[four..four + 4],
        b"time",
        "Appendix A's first word"
    );
    assert_eq!(&DICTIONARY[four + 4..four + 8], b"down");
    // The last length with words is 24, and its last word ends the blob.
    let last = DOFFSET[24] as usize + ((1usize << NDBITS[24]) - 1) * 24;
    assert_eq!(last + 24, DICTIONARY.len());
}

/// **The output ceiling is a refusal, not a truncation.**
///
/// A stream that decodes to more than the caller allowed is a stream the
/// caller cannot use: half a font program is not a font. This is the one
/// place this decoder deliberately differs from `inflate`, whose contract is
/// "corrupt input truncates and warns" because a truncated *image* is still
/// an image.
#[test]
fn the_output_ceiling_refuses_rather_than_truncating() {
    // 1024 identical bytes, from the committed reference vectors.
    let stream = include_bytes!("../../tests/brotli/repeated-byte-q11.br");
    assert_eq!(
        super::brotli_decode(stream, &Limits::new(1 << 20))
            .expect("it decodes with room")
            .len(),
        1024
    );
    assert_eq!(
        super::brotli_decode(stream, &Limits::new(16)),
        Err(super::BrotliError::ExceedsOutputLimit { limit: 16 })
    );
}

/// **Every prefix of every reference vector is a refusal or a short read,
/// never a panic.**
///
/// Ruling 1's standing property, run over the one corpus that is guaranteed
/// to be *nearly* valid at every length — which is where a decoder that
/// trusts a header it has already read falls over.
#[test]
fn every_truncation_of_a_real_stream_is_refused_rather_than_panicking() {
    for stream in [
        &include_bytes!("../../tests/brotli/english-prose-q11.br")[..],
        &include_bytes!("../../tests/brotli/sfnt-shaped-q11.br")[..],
        &include_bytes!("../../tests/brotli/utf8-text-q11.br")[..],
    ] {
        for cut in 0..stream.len() {
            let _ = super::brotli_decode(&stream[..cut], &Limits::new(1 << 16));
        }
    }
}

// ---- the filter's door ------------------------------------------------------

/// `input` through the filter's door, under `limit` bytes of output: what
/// decoded, whether that was all of it, and what it warned.
fn filtered(input: &[u8], limit: usize) -> (Vec<u8>, bool, Vec<Warning>) {
    let mut w = Warnings::default();
    let (data, complete) =
        super::brotli_bytes(input, &Limits::new(limit), Tail::WhiteSpace, &mut w);
    (data, complete, w.into_vec())
}

/// A committed reference stream of each shape a decode can be stopped in the
/// middle of: a copy, a dictionary word, a stored meta-block, and literals
/// under more than one prefix code.
fn streams() -> [&'static [u8]; 5] {
    [
        include_bytes!("../../tests/brotli/repeated-byte-q11.br"),
        include_bytes!("../../tests/brotli/english-prose-q11.br"),
        include_bytes!("../../tests/brotli/incompressible-q11.br"),
        include_bytes!("../../tests/brotli/utf8-text-q11.br"),
        include_bytes!("../../tests/brotli/sfnt-shaped-q11.br"),
    ]
}

/// RFC 7932's packing order (§1.5.1), for the streams nobody's encoder
/// writes: each field from the least significant bit of a byte upward.
#[derive(Default)]
struct Packed {
    bytes: Vec<u8>,
    held: usize,
}

impl Packed {
    /// `count` bits of `value`, the least significant first.
    fn put(&mut self, value: u64, count: u32) -> &mut Self {
        for at in 0..count {
            if self.held % 8 == 0 {
                self.bytes.push(0);
            }
            let last = self.bytes.len() - 1;
            self.bytes[last] |= (((value >> at) & 1) as u8) << (self.held % 8);
            self.held += 1;
        }
        self
    }

    /// §9.1's one-bit spelling of a window of sixteen bits.
    fn window_16(&mut self) -> &mut Self {
        self.put(0, 1)
    }

    /// RFC 9841 §6's fourteen bits: the eight that mark a large window, and
    /// its WBITS in six.
    fn large_window(&mut self, wbits: u64) -> &mut Self {
        self.put(0b0001_0001, 8).put(wbits, 6)
    }

    /// §9.2's uncompressed meta-block of at most 65536 bytes.
    fn stored(&mut self, data: &[u8]) -> &mut Self {
        self.put(0, 1).put(0, 2).put(data.len() as u64 - 1, 16);
        self.put(1, 1);
        self.held = self.bytes.len() * 8;
        self.bytes.extend_from_slice(data);
        self.held += data.len() * 8;
        self
    }

    /// §9.2's empty last meta-block: the stream ends at its second bit.
    fn end(&mut self) -> Vec<u8> {
        self.put(0b11, 2);
        core::mem::take(&mut self.bytes)
    }

    /// The header of a compressed meta-block of `mlen` bytes in `nibbles`
    /// nibbles, last or not, through its context maps: one block type and one
    /// prefix code of each kind, NPOSTFIX and NDIRECT zero.
    fn compressed(&mut self, last: bool, mlen: u64, nibbles: u32) -> &mut Self {
        self.put(u64::from(last), 1);
        if last {
            self.put(0, 1); // ISLASTEMPTY
        }
        self.put(u64::from(nibbles - 4), 2);
        self.put(mlen - 1, nibbles * 4);
        if !last {
            self.put(0, 1); // ISUNCOMPRESSED
        }
        self.put(0, 3); // NBLTYPESL, NBLTYPESI and NBLTYPESD, one each
        self.put(0, 6); // NPOSTFIX and NDIRECT
        self.put(0, 2); // the literal block type's context mode
        self.put(0, 2) // NTREESL and NTREESD, one each
    }

    /// §3.4's simple prefix code over `symbols`, at most three of them, each
    /// written in `width` bits.
    fn code(&mut self, symbols: &[u64], width: u32) -> &mut Self {
        self.put(1, 2).put(symbols.len() as u64 - 1, 2);
        for &symbol in symbols {
            self.put(symbol, width);
        }
        self
    }
}

/// §5's insert-and-copy symbol for an insert length code and a copy length
/// code below eight, with its distance coded.
fn insert_and_copy(insert: u64, copy: u64) -> u64 {
    assert!(insert < 8 && copy < 8);
    128 + (insert << 3) + copy
}

/// **A stream cut anywhere gives what came before the cut.**
///
/// The filters' contract, where the strict door gives nothing: the output is
/// a prefix of the whole, it is not called complete, and the one warning says
/// the input ran out.
#[test]
fn a_stream_cut_short_keeps_what_decoded_before_the_cut() {
    for (at, stream) in streams().into_iter().enumerate() {
        let whole = super::brotli_decode(stream, &Limits::new(1 << 16)).expect("it decodes");
        let mut longest = 0;
        for cut in 0..stream.len() {
            let (data, complete, warnings) = filtered(&stream[..cut], 1 << 16);
            assert!(whole.starts_with(&data), "stream {at} cut at {cut}");
            assert!(data.len() >= longest, "stream {at}: less at {cut}");
            assert!(!complete, "stream {at} cut at {cut}");
            assert_eq!(warnings, vec![Warning::TruncatedInput], "{at} at {cut}");
            longest = data.len();
        }
        // The repeated byte is one command, in the last byte of its stream;
        // every other stream has data before its last byte.
        assert_eq!(longest > 0, at > 0, "stream {at} kept {longest} bytes");
        assert_eq!(filtered(stream, 1 << 16), (whole, true, Vec::new()));
    }
}

/// **A stored meta-block cut short gives the bytes of it that are there.**
#[test]
fn a_stored_block_cut_short_keeps_the_bytes_present() {
    let body = b"the trivial compressor of RFC 7932 section 11.1";
    let stream = Packed::default().window_16().stored(body).end();
    let header = stream.len() - 1 - body.len();
    for present in 0..=body.len() {
        let (data, complete, warnings) = filtered(&stream[..header + present], 1 << 16);
        assert_eq!(data, &body[..present]);
        assert!(!complete);
        assert_eq!(warnings, vec![Warning::TruncatedInput]);
    }
}

/// **The ceiling is reached exactly, whatever the byte past it came from.**
#[test]
fn the_filter_fills_its_ceiling_and_says_so() {
    for stream in streams() {
        let whole = super::brotli_decode(stream, &Limits::new(1 << 16)).expect("it decodes");
        for limit in 0..whole.len() {
            let (data, complete, warnings) = filtered(stream, limit);
            assert_eq!(data, &whole[..limit], "a ceiling of {limit}");
            assert!(!complete, "a ceiling of {limit}");
            assert_eq!(warnings, vec![Warning::OutputCapHit], "at {limit}");
        }
        assert_eq!(
            filtered(stream, whole.len()),
            (whole, true, Vec::new()),
            "a ceiling of exactly the whole"
        );
    }
}

/// **A broken rule keeps what stood before it, and is named.**
#[test]
fn a_corrupt_meta_block_keeps_what_decoded_before_it() {
    let mut w = Packed::default();
    w.window_16().stored(b"kept");
    // §9.2: a last meta-block may not declare itself metadata.
    w.put(0b01, 2).put(3, 2).put(0, 16);
    let (data, complete, warnings) = filtered(&w.bytes, 1 << 16);
    assert_eq!(data, b"kept");
    assert!(!complete);
    assert_eq!(warnings, vec![Warning::CorruptBrotliStream]);
}

/// **What follows the end of a stream is garbage unless it is white space.**
///
/// 7.3.8.1's end-of-line, counted into a stream's `/Length`, is no damage;
/// any other byte is, and so is a fill bit §9.2 says must be zero. All of the
/// data stands either way, so the decode is complete.
#[test]
fn what_follows_the_last_meta_block_is_garbage_unless_white_space() {
    for stream in streams() {
        let whole = super::brotli_decode(stream, &Limits::new(1 << 16)).expect("it decodes");
        for (tail, warnings) in [
            (&b"\n"[..], vec![]),
            (b"\r\n", vec![]),
            (b" \t\0\x0c\r\n", vec![]),
            (b"x", vec![Warning::TrailingGarbage]),
            (b"\r\nendstream", vec![Warning::TrailingGarbage]),
        ] {
            let input = [stream, tail].concat();
            assert_eq!(
                filtered(&input, 1 << 16),
                (whole.clone(), true, warnings),
                "{tail:?}"
            );
        }
    }
    let mut stream = Packed::default().window_16().stored(b"data").end();
    assert_eq!(filtered(&stream, 64), (b"data".to_vec(), true, Vec::new()));
    *stream.last_mut().expect("a last byte") |= 0b0000_0100;
    assert_eq!(
        filtered(&stream, 64),
        (b"data".to_vec(), true, vec![Warning::TrailingGarbage])
    );
}

/// **RFC 9841 §6's large window is read by the filter and refused by the
/// strict door.**
///
/// "ab", then nine bytes from two back, under a distance code whose alphabet
/// is 16 + (124 << 0) = 140 symbols and so is written in eight bits where a
/// regular window's 64 take six: a decoder that took the window and kept the
/// regular alphabet reads the rest of the stream two bits out of step.
#[test]
fn a_large_window_stream_decodes_through_the_filter_alone() {
    let stream = |wbits: u64| {
        let mut w = Packed::default();
        w.large_window(wbits).compressed(true, 11, 4);
        w.code(&[u64::from(b'a'), u64::from(b'b')], 8);
        w.code(&[insert_and_copy(2, 7)], 10);
        w.code(&[16], 8);
        // The one command: 'a', 'b', and distance symbol 16's one extra bit,
        // which makes §4's formula ((2 << 1) - 4) + 1 + 1.
        w.put(0b10, 2).put(1, 1);
        w.bytes
    };
    for wbits in [10, 24, 25, 30, 62] {
        let bytes = stream(wbits);
        assert_eq!(
            filtered(&bytes, 64),
            (b"abababababa".to_vec(), true, Vec::new()),
            "a window of {wbits} bits"
        );
        assert_eq!(
            super::brotli_decode(&bytes, &Limits::new(64)),
            Err(super::BrotliError::Malformed(
                "the reserved window-size pattern"
            ))
        );
    }
    // §6: "Must have value in range 10 to 62", and the eighth bit is a zero.
    for wbits in [0, 9, 63] {
        assert_eq!(
            filtered(&stream(wbits), 64),
            (Vec::new(), false, vec![Warning::CorruptBrotliStream]),
            "a window of {wbits} bits"
        );
    }
    let mut reserved = stream(24);
    reserved[0] |= 0b1000_0000;
    assert_eq!(
        filtered(&reserved, 64),
        (Vec::new(), false, vec![Warning::CorruptBrotliStream])
    );
}

/// **A large window reaches past the regular one's 16 MiB.**
///
/// A stored block, a meta-block of 2^24 bytes that are one literal and its
/// repeat, then a copy of the stored block from across them. Under a window
/// of 24 bits that distance is past the window, so the same command names a
/// dictionary word instead (§8).
#[test]
fn a_large_window_copy_reaches_past_sixteen_mebibytes() {
    const RUN: u64 = 1 << 24;
    let marker = b"the marker";
    let stream = |wbits: u64| {
        let mut w = Packed::default();
        w.large_window(wbits).stored(marker);
        // One literal, then RUN - 1 bytes from one back: insert code 1 and
        // copy code 23, 2118 bytes and 24 extra bits more, in §5's cell of
        // the symbols from 384.
        w.compressed(false, RUN, 6);
        w.code(&[u64::from(b'-')], 8);
        w.code(&[384 + (1 << 3) + 7], 10);
        w.code(&[16], 8);
        w.put(RUN - 1 - 2118, 24).put(0, 1);
        // No literal, then ten bytes, copy code 8 with its one extra bit
        // zero, in the cell of the symbols from 192. The distance is §4's
        // formula inverted: 2^24 + 10 + 3 is 2 << 23 and 13 over.
        w.compressed(true, marker.len() as u64, 4);
        w.code(&[u64::from(b'-')], 8);
        w.code(&[192], 10);
        w.code(&[16 + 2 * (23 - 1)], 8);
        w.put(0, 1).put(13, 23);
        w.bytes
    };

    let ends = |wbits: u64| {
        let (data, complete, warnings) = filtered(&stream(wbits), 1 << 25);
        assert_eq!((complete, warnings), (true, Vec::new()), "{wbits} bits");
        assert_eq!(data.len(), 2 * marker.len() + RUN as usize, "{wbits} bits");
        assert!(data.starts_with(marker), "{wbits} bits");
        data[data.len() - marker.len()..].to_vec()
    };
    assert_eq!(ends(25), marker);
    // The word's number is what the distance is past the window by.
    let word = DOFFSET[10] as usize + (10 + 16 - 1) * 10;
    assert_eq!(ends(24), &DICTIONARY[word..word + 10]);
}

/// **No distance symbol of a large window may reach past 2^63 - 4.**
///
/// RFC 9841 §6's own limit, at the symbol either side of it: under NPOSTFIX
/// and NDIRECT of zero, symbol 137 has 61 extra bits and an odd half, so it
/// reaches exactly (3 << 61) - 4 + 2^61 = 2^63 - 4, and symbol 138 has 62.
/// Neither is used, only declared: the meta-block ends with its insert.
#[test]
fn a_large_windows_distance_alphabet_ends_at_the_limit() {
    let stream = |symbol: u64| {
        let mut w = Packed::default();
        w.large_window(62).compressed(true, 2, 4);
        w.code(&[u64::from(b'a')], 8);
        w.code(&[insert_and_copy(2, 0)], 10);
        w.code(&[symbol], 8);
        w.bytes
    };
    assert_eq!(super::largest_distance(137, 0, 0), (1 << 63) - 4);
    assert_eq!(super::largest_distance(138, 0, 0), 3 * (1 << 62) - 4);
    assert_eq!(filtered(&stream(137), 8), (b"aa".to_vec(), true, vec![]));
    for symbol in [138, 139] {
        assert_eq!(
            filtered(&stream(symbol), 8),
            (Vec::new(), false, vec![Warning::CorruptBrotliStream]),
            "symbol {symbol}"
        );
    }
}
