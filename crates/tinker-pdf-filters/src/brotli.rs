//! Brotli (RFC 7932), read: `brotli_encode.rs` writes what this reads.
//!
//! Feature documentation: `docs/features/filters.md`.
//!
//! # Two callers, two contracts
//!
//! [`brotli_decode`] is the strict door, for a container that wraps one whole
//! stream and can use none of it if any of it is wrong: WOFF2, whose Brotli
//! stream is a transformed sfnt. It is here rather than in `tinker-pdf-font`
//! for the reason `inflate_raw` and `crc32` are here — it is a decompressor,
//! and a container that needs one reaches *down* for it — and it refuses a
//! stream that breaks one of RFC 7932's rules, by name. The stream ends at its
//! last meta-block, and what follows that is not read.
//!
//! [`brotli_bytes`] is the filter's, for a stream whose `/Filter` names
//! `/BrotliDecode`, under the contract every filter here keeps: corrupt input
//! truncates and warns, and never errors. It returns what decoded before the
//! damage, the output ceiling or the end of a stream cut short, and names
//! which it was. It also reads the one form RFC 9841 adds to a bare stream,
//! §6's **large window** — a window of up to 2⁶² bytes under a stream header
//! §9.1 reserves, and distance codes of up to 62 extra bits to reach across
//! it — which the strict door refuses, because WOFF2 is defined on RFC 7932.
//!
//! # What a Brotli stream is, in one paragraph
//!
//! A stream is a window size and then meta-blocks (§9). Each meta-block
//! carries its own prefix codes and decodes to a run of commands, each an
//! `<insert length, copy length>` pair: some literal bytes, then a copy from
//! earlier output. Three things make it not-DEFLATE. The prefix code used for
//! a literal depends on a **context** — the previous two output bytes, mapped
//! through one of four context modes (§7.1) and a per-meta-block context map;
//! the code used for anything can change mid-meta-block through
//! **block-switch commands** (§6); and a copy whose distance reaches past the
//! start of the output is not an error but a reference into a **122 KiB
//! static dictionary** (§8), 121 transformations of which are addressable.
//!
//! # The dictionary is vendored data, not a table somebody typed out
//!
//! `data/brotli/dictionary.bin` is Appendix A's `DICT` array, declared in
//! `THIRDPARTY.md` and licensed BSD-3-Clause as an IETF Trust Code Component.
//! It is embedded with `include_bytes!` unconditionally: a Brotli decoder that
//! cannot resolve a dictionary reference is not a Brotli decoder, it is one
//! that works until it meets a real file. 120 KiB is the price, and it is
//! recorded rather than hidden behind a feature nothing could safely turn off.
//!
//! Four of the tables here carry the RFC's own published CRC-32 check values —
//! the dictionary, Appendix B's transformations, and §7.1's three context
//! lookups. Every one is asserted in a test below, so a transcription slip is
//! caught by the specification rather than by a font that renders wrong.
//!
//! # Never panics, and never spins
//!
//! Ruling 1. Every read is bounds-checked, every length is checked or
//! saturating, and output is capped by [`Limits::max_output`]. Two loops in
//! this format can be made to consume nothing: a prefix code with one symbol
//! reads **no bits** (§3.4, §3.5), and a static-dictionary transform can
//! produce an **empty** word (`OmitFirst9` of a four-byte word). A command
//! that did both would neither advance the reader nor grow the output, so
//! [`BrotliError::Malformed`] names that case explicitly rather than trusting
//! the input to make progress.

use crate::{Limits, Tail, Warning, Warnings};

/// Appendix A's `DICT`, vendored verbatim (`THIRDPARTY.md`).
pub(crate) const DICTIONARY: &[u8] = include_bytes!("../data/brotli/dictionary.bin");

/// §8: the bit-depth array that says how many words there are of each length.
pub(crate) const NDBITS: [u8; 25] = [
    0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5,
];

/// §8's `DOFFSET` recursion, evaluated once at first use rather than at
/// compile time, as every table the codec crates derive is (P-19.1).
pub(crate) static DOFFSET: std::sync::LazyLock<[u32; 25]> = std::sync::LazyLock::new(|| {
    let mut out = [0u32; 25];
    for length in 0..24usize {
        let words = if length < 4 {
            0
        } else {
            1u32 << NDBITS[length]
        };
        // `length` is below 24.
        out[length + 1] = out[length] + (length as u32) * words;
    }
    out
});

/// The longest code any prefix code in this format may have (§3.5's
/// `32768 >> code length` bookkeeping bottoms out at 15).
const MAX_CODE_BITS: u32 = 15;
/// The bits a prefix code's table is looked up by, at most: a code that long
/// or shorter is one look, and few symbols have a longer one.
const TABLE_BITS: u32 = 9;

/// §4: the most extra bits a distance code has, under a window of §9.1's.
const MAX_DISTANCE_BITS: u32 = 24;

/// RFC 9841 §6: the most a distance code of a large-window stream has.
const MAX_LARGE_DISTANCE_BITS: u32 = 62;

/// RFC 9841 §6: the largest distance a symbol of a large-window stream's
/// distance alphabet may be able to represent, `(1 << 63) - 4`.
const MAX_LARGE_DISTANCE: u128 = (1 << 63) - 4;

/// §8: a static-dictionary copy length outside this range is invalid.
pub(crate) const MIN_DICT_WORD: usize = 4;
pub(crate) const MAX_DICT_WORD: usize = 24;

/// Why a Brotli stream did not decode.
///
/// Three variants and no more, because a caller can only do three things:
/// ask for more bytes, refuse the file, or raise its ceiling.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrotliError {
    /// The stream ended before the last meta-block completed (§10: "If the
    /// stream ends before the completion of the last meta-block, then the
    /// stream should be rejected as invalid").
    Truncated,
    /// A rule the format states was broken. The string names the rule, not
    /// the byte, because the byte is rarely where the damage started.
    Malformed(&'static str),
    /// [`Limits::max_output`] was reached. A refusal rather than a truncation:
    /// half a font program is not a font, and the caller asked for a ceiling
    /// precisely so it would hear about this.
    ExceedsOutputLimit { limit: usize },
}

impl core::fmt::Display for BrotliError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            BrotliError::Truncated => write!(f, "the brotli stream ended mid-meta-block"),
            BrotliError::Malformed(why) => write!(f, "malformed brotli stream: {why}"),
            BrotliError::ExceedsOutputLimit { limit } => {
                write!(f, "the brotli stream decodes to more than {limit} bytes")
            }
        }
    }
}

impl std::error::Error for BrotliError {}

/// Decodes one Brotli stream (RFC 7932 §10).
///
/// `limits` bounds the output, and it is not advisory: a few hundred bytes of
/// Brotli can name gigabytes through the copy machinery, which is a
/// denial-of-service primitive without a ceiling.
///
/// # Errors
///
/// [`BrotliError`] — truncated input, a rule of the format broken, or the
/// output ceiling reached.
pub fn brotli_decode(input: &[u8], limits: &Limits) -> Result<Vec<u8>, BrotliError> {
    brotli_decode_counted(input, limits).0
}

/// [`brotli_decode`], and the steps it took
/// (`docs/design/resource-exhaustion.md`, "The counters"): each read of the
/// bit stream — a bit, a field, or a byte of an uncompressed meta-block — and
/// each byte returned.
pub fn brotli_decode_counted(input: &[u8], limits: &Limits) -> (Result<Vec<u8>, BrotliError>, u64) {
    let mut decoder = Decoder::new(input, limits, false);
    let result = decoder.run();
    let written = u64::try_from(decoder.out.len()).unwrap_or(u64::MAX);
    let steps = decoder.bits.reads.saturating_add(written);
    (result.map(|()| core::mem::take(&mut decoder.out)), steps)
}

/// BrotliDecode's byte layer: `input` as one Brotli stream, its window
/// regular (RFC 7932) or large (RFC 9841 §6), under the filters' contract —
/// whatever decoded, and whether that is all of it.
///
/// A stream cut short is [`Warning::TruncatedInput`], a broken rule
/// [`Warning::CorruptBrotliStream`], and output that would pass the ceiling
/// [`Warning::OutputCapHit`], each with every byte decoded before it, a copy
/// or a stored block cut where the output or the input ends. A stream that
/// ends is complete, and what follows it — a fill bit of its last byte that
/// is not zero (§9.2), or bytes `tail` calls garbage — is
/// [`Warning::TrailingGarbage`].
pub(crate) fn brotli_bytes(
    input: &[u8],
    limits: &Limits,
    tail: Tail,
    w: &mut Warnings,
) -> (Vec<u8>, bool) {
    let mut decoder = Decoder::new(input, limits, true);
    let result = decoder.run();
    w.step_by(decoder.bits.reads);
    let complete = result.is_ok();
    match result {
        Ok(()) => {
            let (fill, rest) = decoder.bits.after();
            if fill != 0 || tail.garbage(rest) {
                w.push(Warning::TrailingGarbage);
            }
        }
        Err(BrotliError::Truncated) => w.push(Warning::TruncatedInput),
        Err(BrotliError::Malformed(_)) => w.push(Warning::CorruptBrotliStream),
        Err(BrotliError::ExceedsOutputLimit { .. }) => w.push(Warning::OutputCapHit),
    }
    (decoder.out, complete)
}

// ---- the bit reader ---------------------------------------------------------

/// §1.5.1: elements are packed from the least significant bit of each byte
/// upward, integers least-significant-bit first and prefix codes
/// most-significant bit of the code first.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    /// Position in **bits** from the start of `data`.
    at: usize,
    /// Reads made: each bit, each field, each symbol and each byte of a run
    /// of bytes.
    reads: u64,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Bits<'a> {
        Bits {
            data,
            at: 0,
            reads: 0,
        }
    }

    /// The bits ahead, the first of them lowest: at least 57, with zeros past
    /// the input's end.
    fn ahead(&self) -> u64 {
        let rest = self.data.get(self.at >> 3..).unwrap_or_default();
        let word = match rest.first_chunk() {
            Some(bytes) => u64::from_le_bytes(*bytes),
            None => rest
                .iter()
                .rev()
                .fold(0, |word, &byte| word << 8 | u64::from(byte)),
        };
        word >> (self.at & 7)
    }

    /// Reads the next `n` of the bits [`Bits::ahead`] shows, if the input has
    /// them all.
    fn take(&mut self, n: u32) -> Result<(), BrotliError> {
        self.reads = self.reads.saturating_add(1);
        let to = self.at + n as usize;
        if to.div_ceil(8) > self.data.len() {
            return Err(BrotliError::Truncated);
        }
        self.at = to;
        Ok(())
    }

    fn read_bit(&mut self) -> Result<u32, BrotliError> {
        self.read_bits(1)
    }

    /// `n` integer bits, least significant first. `n` is at most 24 anywhere
    /// in this format.
    fn read_bits(&mut self, n: u32) -> Result<u32, BrotliError> {
        debug_assert!(n <= 24, "no field in RFC 7932 is wider than 24 bits");
        let value = self.ahead() & ((1u64 << n) - 1);
        self.take(n)?;
        Ok(value as u32)
    }

    /// `n` integer bits, least significant first, for the one field wider
    /// than 24: a large-window distance code's extra bits, at most 62 (RFC
    /// 9841 §6).
    fn read_wide(&mut self, n: u32) -> Result<u64, BrotliError> {
        let mut value = 0u64;
        let mut got = 0;
        while got < n {
            let take = (n - got).min(24);
            value |= u64::from(self.read_bits(take)?) << got;
            got += take;
        }
        Ok(value)
    }

    /// Skips to the next byte boundary. §9.2 requires the skipped bits to be
    /// zero in every place this is called, and says so three times.
    fn align(&mut self, why: &'static str) -> Result<(), BrotliError> {
        while self.at & 7 != 0 {
            if self.read_bit()? != 0 {
                return Err(BrotliError::Malformed(why));
            }
        }
        Ok(())
    }

    /// Up to `n` whole bytes from a byte-aligned position: fewer where the
    /// input ends first.
    fn take_bytes(&mut self, n: usize) -> &'a [u8] {
        debug_assert!(self.at & 7 == 0, "take_bytes is only called after align");
        let rest = self.data.get(self.at >> 3..).unwrap_or_default();
        let out = rest.get(..n).unwrap_or(rest);
        self.reads = self
            .reads
            .saturating_add(u64::try_from(out.len()).unwrap_or(u64::MAX));
        self.at += out.len() * 8;
        out
    }

    /// What follows the bits read so far: the rest of the byte they end in,
    /// and the bytes after it.
    fn after(&self) -> (u8, &'a [u8]) {
        let used = self.at & 7;
        let fill = match used {
            0 => 0,
            _ => self.data.get(self.at >> 3).map_or(0, |byte| byte >> used),
        };
        let rest = self.data.get(self.at.div_ceil(8)..).unwrap_or_default();
        (fill, rest)
    }
}

// ---- prefix codes -----------------------------------------------------------

/// A canonical prefix code (§3.2): a table for the codes of at most
/// [`TABLE_BITS`], and the counts-and-symbols form for the longer ones.
pub(crate) struct PrefixCode {
    /// By the next bits, as many as the longest code has or [`TABLE_BITS`]:
    /// the symbol their code stands for and the code's length, or a length of
    /// 0 where the code is longer.
    table: Vec<(u16, u8)>,
    /// `counts[len]` is how many symbols have a code of that length.
    counts: [u16; MAX_CODE_BITS as usize + 1],
    /// Symbols ordered by `(code length, symbol)`, which *is* the canonical
    /// order (§3.2: codes of a length are consecutive, in symbol order).
    symbols: Vec<u16>,
    /// §3.4 and §3.5 both admit a code whose single symbol has a **zero
    /// length**: no bits are emitted and none are read.
    single: Option<u16>,
}

impl PrefixCode {
    fn single(symbol: u16) -> PrefixCode {
        PrefixCode {
            table: Vec::new(),
            counts: [0; MAX_CODE_BITS as usize + 1],
            symbols: Vec::new(),
            single: Some(symbol),
        }
    }

    /// Builds the canonical code from a length per symbol.
    ///
    /// Rejects an incomplete or over-subscribed code, which §3.5 states as the
    /// `sum(32768 >> length) == 32768` rule.
    fn from_lengths(lengths: &[u8]) -> Result<PrefixCode, BrotliError> {
        let mut counts = [0u16; MAX_CODE_BITS as usize + 1];
        let mut used = 0u32;
        for &len in lengths {
            if len == 0 {
                continue;
            }
            if u32::from(len) > MAX_CODE_BITS {
                return Err(BrotliError::Malformed("a code length exceeded 15 bits"));
            }
            counts[len as usize] = counts[len as usize].saturating_add(1);
            used += 1;
        }
        if used == 0 {
            return Err(BrotliError::Malformed("a prefix code with no symbols"));
        }

        // §3.5: "the sum of (32768 >> code length) ... must be equal to
        // 32768". Under-full is ambiguous and over-full is unrepresentable;
        // both are rejected rather than decoded into something.
        let mut space = 0u32;
        for len in 1..=MAX_CODE_BITS {
            space += u32::from(counts[len as usize]) << (MAX_CODE_BITS - len);
        }
        if space != 1 << MAX_CODE_BITS {
            return Err(BrotliError::Malformed(
                "a prefix code that is not exactly full",
            ));
        }

        let mut offsets = [0usize; MAX_CODE_BITS as usize + 2];
        for len in 1..=MAX_CODE_BITS as usize {
            offsets[len + 1] = offsets[len] + counts[len] as usize;
        }
        let mut symbols = vec![0u16; used as usize];
        let mut next = offsets;
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let slot = next[len as usize];
            // The slot is in range because `used` counted exactly these
            // symbols and `offsets` partitioned that many places.
            if let Some(cell) = symbols.get_mut(slot) {
                *cell = symbol as u16;
            }
            next[len as usize] = slot + 1;
        }

        let longest = (1..=MAX_CODE_BITS)
            .rev()
            .find(|&len| counts[len as usize] != 0)
            .unwrap_or(0);
        let mut table = vec![(0, 0); 1 << longest.min(TABLE_BITS)];
        let mut code = 0u16;
        let mut coded = symbols.iter();
        for len in 1..=longest.min(TABLE_BITS) {
            for &symbol in coded.by_ref().take(usize::from(counts[len as usize])) {
                // A code's first bit is read first, and is its highest.
                let first = usize::from(code.reverse_bits() >> (u16::BITS - len));
                for entry in table.iter_mut().skip(first).step_by(1 << len) {
                    *entry = (symbol, len as u8);
                }
                code += 1;
            }
            code <<= 1;
        }

        Ok(PrefixCode {
            table,
            counts,
            symbols,
            single: None,
        })
    }

    /// Reads one symbol, most significant bit of the code first (§1.5.1).
    pub(crate) fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, BrotliError> {
        if let Some(symbol) = self.single {
            return Ok(symbol);
        }
        let ahead = bits.ahead();
        let looked = ahead as usize & self.table.len().wrapping_sub(1);
        let (symbol, len) = match self.table.get(looked) {
            Some(&(symbol, len)) if len != 0 => (symbol, u32::from(len)),
            _ => self.longer(ahead)?,
        };
        // Where the input ends inside the code, the zeros `ahead` puts there
        // complete one longer than what is left of it.
        bits.take(len)?;
        Ok(symbol)
    }

    /// The symbol the code at the start of `ahead` stands for, and the code's
    /// length, by one comparison for each length.
    fn longer(&self, ahead: u64) -> Result<(u16, u32), BrotliError> {
        let mut code = 0u32;
        let mut first = 0u32;
        let mut index = 0usize;
        for len in 1..=MAX_CODE_BITS {
            code |= (ahead >> (len - 1)) as u32 & 1;
            let count = u32::from(self.counts[len as usize]);
            if code - first < count {
                let at = index + (code - first) as usize;
                let symbol = self.symbols.get(at).copied();
                return Ok((
                    symbol.ok_or(BrotliError::Malformed(
                        "a prefix code index ran off its table",
                    ))?,
                    len,
                ));
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(BrotliError::Malformed("a prefix code overran 15 bits"))
    }

    /// The largest symbol this code has a word for.
    fn largest(&self) -> Option<u16> {
        self.symbols.iter().copied().max().or(self.single)
    }
}

/// §3.4's `ALPHABET_BITS`: the smallest width that can hold every symbol.
pub(crate) fn alphabet_bits(size: usize) -> u32 {
    match size.checked_sub(1) {
        None | Some(0) => 0,
        Some(top) => usize::BITS - top.leading_zeros(),
    }
}

/// Reads one prefix code: simple (§3.4) or complex (§3.5), told apart by the
/// first two bits.
pub(crate) fn read_prefix_code(
    bits: &mut Bits<'_>,
    alphabet: usize,
) -> Result<PrefixCode, BrotliError> {
    if alphabet == 0 {
        return Err(BrotliError::Malformed(
            "a prefix code over an empty alphabet",
        ));
    }
    let hskip = bits.read_bits(2)?;
    if hskip == 1 {
        return read_simple_prefix_code(bits, alphabet);
    }
    read_complex_prefix_code(bits, alphabet, hskip)
}

fn read_simple_prefix_code(
    bits: &mut Bits<'_>,
    alphabet: usize,
) -> Result<PrefixCode, BrotliError> {
    let width = alphabet_bits(alphabet);
    let nsym = bits.read_bits(2)? as usize + 1;
    let mut chosen = [0u16; 4];
    for i in 0..nsym {
        let symbol = bits.read_bits(width)? as usize;
        // §3.4: "If the integer value is greater than or equal to the alphabet
        // size, or the value is identical to a previous value, then the stream
        // should be rejected as invalid."
        if symbol >= alphabet {
            return Err(BrotliError::Malformed(
                "a simple prefix code named a symbol outside its alphabet",
            ));
        }
        if chosen.iter().take(i).any(|&s| usize::from(s) == symbol) {
            return Err(BrotliError::Malformed(
                "a simple prefix code repeated a symbol",
            ));
        }
        chosen[i] = symbol as u16;
    }

    if nsym == 1 {
        return Ok(PrefixCode::single(chosen[0]));
    }
    // §3.4's four shapes. The lengths are per symbol *in the order decoded*,
    // and `from_lengths` re-sorts them into canonical order, which is the
    // "prefix codes of the same bit length must be assigned to the symbols in
    // sorted order" rule two paragraphs above.
    let lengths: [u8; 4] = match nsym {
        2 => [1, 1, 0, 0],
        3 => [1, 2, 2, 0],
        _ => {
            if bits.read_bit()? == 0 {
                [2, 2, 2, 2]
            } else {
                [1, 2, 3, 3]
            }
        }
    };

    let mut per_symbol = vec![0u8; alphabet];
    for i in 0..nsym {
        if let Some(cell) = per_symbol.get_mut(usize::from(chosen[i])) {
            *cell = lengths[i];
        }
    }
    PrefixCode::from_lengths(&per_symbol)
}

/// §3.5: the order the code-length alphabet's own lengths arrive in.
pub(crate) const CODE_LENGTH_ORDER: [usize; 18] =
    [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// §3.5's fixed variable-length code over code lengths 0..5, written as the
/// tree it is. The specification gives it as bit patterns "parsed from right
/// to left", which is exactly first-bit-read-is-rightmost:
///
/// ```text
/// 0 -> 00     1 -> 0111   2 -> 011
/// 3 -> 10     4 -> 01     5 -> 1111
/// ```
fn read_code_length_length(bits: &mut Bits<'_>) -> Result<u8, BrotliError> {
    if bits.read_bit()? == 0 {
        // "00" and "10".
        return Ok(if bits.read_bit()? == 0 { 0 } else { 3 });
    }
    if bits.read_bit()? == 0 {
        // "01".
        return Ok(4);
    }
    if bits.read_bit()? == 0 {
        // "011".
        return Ok(2);
    }
    // "0111" and "1111".
    Ok(if bits.read_bit()? == 0 { 1 } else { 5 })
}

fn read_complex_prefix_code(
    bits: &mut Bits<'_>,
    alphabet: usize,
    hskip: u32,
) -> Result<PrefixCode, BrotliError> {
    // The lengths of the code-length code, in §3.5's order, stopping as soon
    // as the code is full — "any trailing zero code lengths are omitted".
    let mut cl_lengths = [0u8; 18];
    let mut space = 32i32;
    let mut nonzero = 0u32;
    let mut i = hskip as usize;
    while i < CODE_LENGTH_ORDER.len() && space > 0 {
        let len = read_code_length_length(bits)?;
        if len != 0 {
            nonzero += 1;
            space -= 32 >> len;
        }
        cl_lengths[CODE_LENGTH_ORDER[i]] = len;
        i += 1;
    }
    if nonzero != 1 && space != 0 {
        return Err(BrotliError::Malformed(
            "the code-length code is not exactly full",
        ));
    }
    let cl_code = if nonzero == 1 {
        // One non-zero length: §3.5's degenerate case, a code whose single
        // symbol costs no bits.
        let only = cl_lengths
            .iter()
            .position(|&l| l != 0)
            .ok_or(BrotliError::Malformed("a code-length code with no symbols"))?;
        PrefixCode::single(only as u16)
    } else {
        PrefixCode::from_lengths(&cl_lengths)?
    };

    // §3.5's repeat machinery. `prev` starts at 8 — "The previous length is
    // taken to be 8 before any code length code lengths are read."
    let mut lengths = vec![0u8; alphabet];
    let mut written = 0usize;
    let mut prev = 8u8;
    let mut repeat = 0u32;
    let mut repeat_length = 0u8;
    let mut space = 1i64 << MAX_CODE_BITS;
    let mut symbols_used = 0u32;

    while written < alphabet && space > 0 {
        let symbol = cl_code.decode(bits)?;
        if symbol < 16 {
            let len = symbol as u8;
            lengths[written] = len;
            written += 1;
            if len != 0 {
                prev = len;
                symbols_used += 1;
                space -= 1i64 << (MAX_CODE_BITS - u32::from(len));
            }
            repeat = 0;
            continue;
        }

        // 16 repeats the previous non-zero length, 17 repeats a zero; either
        // one following itself *extends* the count rather than starting a new
        // run, and a 16 after a 17 (or the reverse) starts over.
        let (extra, new_length) = if symbol == 16 {
            (2u32, prev)
        } else {
            (3u32, 0u8)
        };
        if repeat_length != new_length {
            repeat = 0;
            repeat_length = new_length;
        }
        let previous = repeat;
        if repeat > 0 {
            repeat = repeat.saturating_sub(2).saturating_mul(1 << extra);
        }
        repeat = repeat
            .saturating_add(bits.read_bits(extra)?)
            .saturating_add(3);
        let run = repeat.saturating_sub(previous) as usize;
        // §3.5: "If the number of times to repeat ... would result in more
        // lengths in total than the number of symbols in the alphabet, then
        // the stream should be rejected as invalid."
        if run > alphabet - written {
            return Err(BrotliError::Malformed(
                "a code-length repeat ran past the alphabet",
            ));
        }
        for _ in 0..run {
            lengths[written] = repeat_length;
            written += 1;
        }
        if repeat_length != 0 {
            symbols_used += run as u32;
            space -= (run as i64) << (MAX_CODE_BITS - u32::from(repeat_length));
        }
    }

    if symbols_used == 1 {
        let only = lengths
            .iter()
            .position(|&l| l != 0)
            .ok_or(BrotliError::Malformed("a prefix code with no symbols"))?;
        return Ok(PrefixCode::single(only as u16));
    }
    if space != 0 {
        return Err(BrotliError::Malformed(
            "a prefix code that is not exactly full",
        ));
    }
    PrefixCode::from_lengths(&lengths)
}

// ---- length and count tables ------------------------------------------------

/// §5's insert length code alphabet: `(extra bits, first length)`.
pub(crate) const INSERT_LENGTHS: [(u32, u32); 24] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (1, 6),
    (1, 8),
    (2, 10),
    (2, 14),
    (3, 18),
    (3, 26),
    (4, 34),
    (4, 50),
    (5, 66),
    (5, 98),
    (6, 130),
    (7, 194),
    (8, 322),
    (9, 578),
    (10, 1090),
    (12, 2114),
    (14, 6210),
    (24, 22594),
];

/// §5's copy length code alphabet: `(extra bits, first length)`.
pub(crate) const COPY_LENGTHS: [(u32, u32); 24] = [
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (0, 6),
    (0, 7),
    (0, 8),
    (0, 9),
    (1, 10),
    (1, 12),
    (2, 14),
    (2, 18),
    (3, 22),
    (3, 30),
    (4, 38),
    (4, 54),
    (5, 70),
    (5, 102),
    (6, 134),
    (7, 198),
    (8, 326),
    (9, 582),
    (10, 1094),
    (24, 2118),
];

/// §6's block count code alphabet: `(extra bits, first count)`.
pub(crate) const BLOCK_COUNTS: [(u32, u32); 26] = [
    (2, 1),
    (2, 5),
    (2, 9),
    (2, 13),
    (3, 17),
    (3, 25),
    (3, 33),
    (3, 41),
    (4, 49),
    (4, 65),
    (4, 81),
    (4, 97),
    (5, 113),
    (5, 145),
    (5, 177),
    (5, 209),
    (6, 241),
    (6, 305),
    (7, 369),
    (8, 497),
    (9, 753),
    (10, 1265),
    (11, 2289),
    (12, 4337),
    (13, 8433),
    (24, 16625),
];

/// §5's insert-and-copy table, as the `(insert code base, copy code base,
/// distance is an implicit zero)` of each 64-symbol cell.
pub(crate) const INSERT_AND_COPY: [(u16, u16, bool); 11] = [
    (0, 0, true),
    (0, 8, true),
    (0, 0, false),
    (0, 8, false),
    (8, 0, false),
    (8, 8, false),
    (0, 16, false),
    (16, 0, false),
    (8, 16, false),
    (16, 8, false),
    (16, 16, false),
];

// ---- the decoder ------------------------------------------------------------

/// One literal block type's context mode (§7.1), as the integers §7.1 assigns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContextMode {
    Lsb6,
    Msb6,
    Utf8,
    Signed,
}

impl ContextMode {
    /// Every mode, at the number §7.1 gives it.
    pub(crate) const ALL: [ContextMode; 4] = [
        ContextMode::Lsb6,
        ContextMode::Msb6,
        ContextMode::Utf8,
        ContextMode::Signed,
    ];

    fn from_bits(value: u32) -> ContextMode {
        ContextMode::ALL[value as usize & 3]
    }

    fn context(self, p1: u8, p2: u8) -> usize {
        let id = match self {
            ContextMode::Lsb6 => p1 & 0x3f,
            ContextMode::Msb6 => p1 >> 2,
            ContextMode::Utf8 => LUT0[p1 as usize] | LUT1[p2 as usize],
            ContextMode::Signed => (LUT2[p1 as usize] << 3) | LUT2[p2 as usize],
        };
        usize::from(id)
    }

    /// The context of the byte at `at` in `out`, by the two before it; the
    /// output's first bytes stand after zeros.
    pub(crate) fn context_at(self, out: &[u8], at: usize) -> usize {
        let back = |by: usize| {
            at.checked_sub(by)
                .and_then(|before| out.get(before))
                .copied()
                .unwrap_or(0)
        };
        self.context(back(1), back(2))
    }
}

/// One block category's switching state (§6).
struct Blocks {
    types: usize,
    type_code: Option<PrefixCode>,
    count_code: Option<PrefixCode>,
    current: usize,
    previous: usize,
    remaining: u32,
}

impl Blocks {
    fn single() -> Blocks {
        Blocks {
            types: 1,
            type_code: None,
            count_code: None,
            current: 0,
            previous: 1,
            // §10: with one block type the count is set to 16777216, which is
            // the largest meta-block, so it never expires.
            remaining: 1 << 24,
        }
    }

    /// Consumes one element of this category, reading a block-switch command
    /// first if the current block is spent (§9.3).
    fn step(&mut self, bits: &mut Bits<'_>) -> Result<(), BrotliError> {
        if self.remaining == 0 {
            let (Some(types), Some(counts)) = (&self.type_code, &self.count_code) else {
                return Err(BrotliError::Malformed(
                    "a block ran out with no block-switch code to renew it",
                ));
            };
            let symbol = usize::from(types.decode(bits)?);
            // §6: symbol 0 is "the block type before this one", 1 is "one
            // more, wrapping", and 2.. are the types themselves.
            let next = match symbol {
                0 => self.previous,
                1 => {
                    if self.current + 1 >= self.types {
                        0
                    } else {
                        self.current + 1
                    }
                }
                other => other
                    .checked_sub(2)
                    .ok_or(BrotliError::Malformed("a block type below zero"))?,
            };
            if next >= self.types {
                return Err(BrotliError::Malformed(
                    "a block type outside the declared range",
                ));
            }
            self.previous = self.current;
            self.current = next;
            self.remaining = read_block_count(bits, counts)?;
            if self.remaining == 0 {
                return Err(BrotliError::Malformed("a block count of zero"));
            }
        }
        self.remaining -= 1;
        Ok(())
    }
}

fn read_block_count(bits: &mut Bits<'_>, code: &PrefixCode) -> Result<u32, BrotliError> {
    let symbol = usize::from(code.decode(bits)?);
    let (extra, base) = *BLOCK_COUNTS
        .get(symbol)
        .ok_or(BrotliError::Malformed("a block count code out of range"))?;
    Ok(base.saturating_add(bits.read_bits(extra)?))
}

/// §9.2's `1..11 bits` count, used for `NBLTYPES*` and `NTREES*`.
pub(crate) fn read_type_count(bits: &mut Bits<'_>) -> Result<usize, BrotliError> {
    if bits.read_bit()? == 0 {
        return Ok(1);
    }
    let n = bits.read_bits(3)?;
    if n == 0 {
        return Ok(2);
    }
    let extra = bits.read_bits(n)?;
    Ok((1usize << n) + 1 + extra as usize)
}

pub(crate) struct Decoder<'a> {
    bits: Bits<'a>,
    /// What has decoded so far, kept whole: it is the window the copies read.
    /// On an error it holds every byte up to where the decode stopped.
    out: Vec<u8>,
    limit: usize,
    /// Whether the caller reads RFC 9841 §6's large-window streams.
    admits_large: bool,
    window: Window,
    /// §4's ring buffer of the four most recent distances, most recent first.
    last: [i64; 4],
}

impl<'a> Decoder<'a> {
    pub(crate) fn new(input: &'a [u8], limits: &Limits, admits_large: bool) -> Decoder<'a> {
        Decoder {
            bits: Bits::new(input),
            out: Vec::new(),
            limit: limits.max_output,
            admits_large,
            window: Window::regular(16),
            // §4: "initialized by the values 16, 15, 11, and 4 ... at the
            // beginning of the *stream*".
            last: [4, 11, 15, 16],
        }
    }

    fn run(&mut self) -> Result<(), BrotliError> {
        self.window = read_window_size(&mut self.bits, self.admits_large)?;
        loop {
            let last = self.bits.read_bit()? == 1;
            if last && self.bits.read_bit()? == 1 {
                // ISLASTEMPTY: the stream ends here.
                return Ok(());
            }
            let nibbles = match self.bits.read_bits(2)? {
                0 => 4,
                1 => 5,
                2 => 6,
                _ => 0,
            };
            if nibbles == 0 {
                if last {
                    return Err(BrotliError::Malformed(
                        "the last meta-block declared itself metadata",
                    ));
                }
                self.skip_metadata()?;
                continue;
            }
            let raw = self.bits.read_bits(nibbles * 4)?;
            // §9.2: "if MNIBBLES is greater than 4, and the last nibble is all
            // zeros, then the stream should be rejected as invalid".
            if nibbles > 4 && raw >> ((nibbles - 1) * 4) == 0 {
                return Err(BrotliError::Malformed(
                    "a meta-block length padded with a zero nibble",
                ));
            }
            let mlen = raw as usize + 1;

            if !last && self.bits.read_bit()? == 1 {
                self.bits
                    .align("the pad before an uncompressed meta-block was not zero")?;
                let body = self.bits.take_bytes(mlen);
                self.push_literals(body)?;
                if body.len() < mlen {
                    return Err(BrotliError::Truncated);
                }
                continue;
            }

            self.meta_block(mlen)?;
            if last {
                return Ok(());
            }
        }
    }

    /// §9.2's empty meta-block, which may carry metadata bytes that are not
    /// part of the output *or* of the sliding window.
    fn skip_metadata(&mut self) -> Result<(), BrotliError> {
        if self.bits.read_bit()? != 0 {
            return Err(BrotliError::Malformed(
                "the reserved bit of an empty meta-block was set",
            ));
        }
        let count = self.bits.read_bits(2)? as usize;
        let skip = if count == 0 {
            0usize
        } else {
            let raw = self.bits.read_bits((count * 8) as u32)?;
            if count > 1 && raw >> ((count - 1) * 8) == 0 {
                return Err(BrotliError::Malformed(
                    "a metadata length padded with a zero byte",
                ));
            }
            raw as usize + 1
        };
        self.bits
            .align("the pad before a metadata block was not zero")?;
        if self.bits.take_bytes(skip).len() < skip {
            return Err(BrotliError::Truncated);
        }
        Ok(())
    }

    /// Appends `bytes`, or as many of them as the ceiling leaves room for.
    fn push_literals(&mut self, bytes: &[u8]) -> Result<(), BrotliError> {
        let room = self.limit.saturating_sub(self.out.len());
        let fits = bytes.get(..room).unwrap_or(bytes);
        self.out.extend_from_slice(fits);
        if fits.len() < bytes.len() {
            return Err(BrotliError::ExceedsOutputLimit { limit: self.limit });
        }
        Ok(())
    }

    fn push_byte(&mut self, byte: u8) -> Result<(), BrotliError> {
        if self.out.len() >= self.limit {
            return Err(BrotliError::ExceedsOutputLimit { limit: self.limit });
        }
        self.out.push(byte);
        Ok(())
    }

    /// One compressed meta-block: the header of §9.2, then the commands of
    /// §9.3.
    #[allow(clippy::too_many_lines)]
    fn meta_block(&mut self, mlen: usize) -> Result<(), BrotliError> {
        let mut literal_blocks = self.read_blocks()?;
        let mut command_blocks = self.read_blocks()?;
        let mut distance_blocks = self.read_blocks()?;

        let npostfix = self.bits.read_bits(2)?;
        let ndirect = self.bits.read_bits(4)? << npostfix;

        let mut modes = Vec::with_capacity(literal_blocks.types);
        for _ in 0..literal_blocks.types {
            modes.push(ContextMode::from_bits(self.bits.read_bits(2)?));
        }

        let literal_trees = read_type_count(&mut self.bits)?;
        let literal_map = self.read_context_map(64 * literal_blocks.types, literal_trees)?;
        let distance_trees = read_type_count(&mut self.bits)?;
        let distance_map = self.read_context_map(4 * distance_blocks.types, distance_trees)?;

        let mut literal_codes = Vec::with_capacity(literal_trees);
        for _ in 0..literal_trees {
            literal_codes.push(read_prefix_code(&mut self.bits, 256)?);
        }
        let mut command_codes = Vec::with_capacity(command_blocks.types);
        for _ in 0..command_blocks.types {
            command_codes.push(read_prefix_code(&mut self.bits, 704)?);
        }
        // §3.3: the distance alphabet is 16 + NDIRECT + (48 << NPOSTFIX), two
        // codes for each count of extra bits a code may have.
        let distance_alphabet =
            16 + ndirect as usize + ((2 * self.window.distance_bits as usize) << npostfix);
        let mut distance_codes = Vec::with_capacity(distance_trees);
        for _ in 0..distance_trees {
            let code = read_prefix_code(&mut self.bits, distance_alphabet)?;
            if self.window.distance_bits > MAX_DISTANCE_BITS
                && code.largest().is_some_and(|top| {
                    largest_distance(top, npostfix, ndirect) > MAX_LARGE_DISTANCE
                })
            {
                return Err(BrotliError::Malformed(
                    "a distance symbol able to reach past 2^63 - 4",
                ));
            }
            distance_codes.push(code);
        }

        let start = self.out.len();
        while self.out.len() - start < mlen {
            let before = self.bits.at;
            let produced = self.out.len();

            command_blocks.step(&mut self.bits)?;
            let command = command_codes
                .get(command_blocks.current)
                .ok_or(BrotliError::Malformed("no prefix code for a block type"))?;
            let symbol = usize::from(command.decode(&mut self.bits)?);
            let (insert_base, copy_base, implicit_zero) =
                *INSERT_AND_COPY
                    .get(symbol >> 6)
                    .ok_or(BrotliError::Malformed(
                        "an insert-and-copy code out of range",
                    ))?;
            let insert_code = usize::from(insert_base) + ((symbol >> 3) & 7);
            let copy_code = usize::from(copy_base) + (symbol & 7);
            let (insert_extra, insert_first) = *INSERT_LENGTHS
                .get(insert_code)
                .ok_or(BrotliError::Malformed("an insert length code out of range"))?;
            let (copy_extra, copy_first) = *COPY_LENGTHS
                .get(copy_code)
                .ok_or(BrotliError::Malformed("a copy length code out of range"))?;
            let insert = insert_first.saturating_add(self.bits.read_bits(insert_extra)?) as usize;
            let copy = copy_first.saturating_add(self.bits.read_bits(copy_extra)?) as usize;

            // §9.3: the insert may not carry the meta-block past MLEN.
            if insert > mlen - (self.out.len() - start) {
                return Err(BrotliError::Malformed(
                    "an insert length ran past the meta-block",
                ));
            }
            // The two bytes before each literal, which stand after zeros at
            // the output's start.
            let behind = |by: usize| {
                let at = self.out.len().checked_sub(by);
                at.and_then(|at| self.out.get(at)).copied().unwrap_or(0)
            };
            let (mut one, mut two) = (behind(1), behind(2));
            for _ in 0..insert {
                literal_blocks.step(&mut self.bits)?;
                let mode = modes
                    .get(literal_blocks.current)
                    .copied()
                    .ok_or(BrotliError::Malformed("no context mode for a block type"))?;
                let context = mode.context(one, two);
                let tree = literal_map
                    .get(64 * literal_blocks.current + context)
                    .copied()
                    .ok_or(BrotliError::Malformed("a literal context map index"))?;
                let code = literal_codes
                    .get(usize::from(tree))
                    .ok_or(BrotliError::Malformed("a literal context map entry"))?;
                let byte = code.decode(&mut self.bits)? as u8;
                self.push_byte(byte)?;
                (one, two) = (byte, one);
            }

            if self.out.len() - start == mlen {
                // §9.3: the copy of the final command is ignored outright.
                break;
            }

            // Two things come back, and the second is not a detail. §4: "When
            // a distance symbol 0 appears, the distance it represents ... is
            // **not** pushed to the ring buffer of last distances; in other
            // words, the expression 'second-to-last distance' means the
            // second-to-last distance that was not represented by a 0 distance
            // symbol". A decoder that pushes it keeps decoding — every byte of
            // that command is right — and every later short code from 4 up
            // reads the wrong slot. So the symbol has to leave this block
            // alongside the distance it produced.
            let (distance, repeats_last) = if implicit_zero {
                // The insert-and-copy code implied the distance rather than
                // coding one, which §4 makes the same case: it *is* the last
                // distance, so it is not pushed either.
                (self.last[0], true)
            } else {
                distance_blocks.step(&mut self.bits)?;
                // §7.2: the distance context is the copy length, saturated at
                // "more than 4".
                let context = match copy {
                    0..=2 => 0usize,
                    3 => 1,
                    4 => 2,
                    _ => 3,
                };
                let tree = distance_map
                    .get(4 * distance_blocks.current + context)
                    .copied()
                    .ok_or(BrotliError::Malformed("a distance context map index"))?;
                let code = distance_codes
                    .get(usize::from(tree))
                    .ok_or(BrotliError::Malformed("a distance context map entry"))?;
                let symbol = usize::from(code.decode(&mut self.bits)?);
                let last = self.last;
                (
                    distance_from_symbol(
                        &mut self.bits,
                        &last,
                        symbol,
                        npostfix,
                        ndirect,
                        self.window.distance_bits,
                    )?,
                    symbol == 0,
                )
            };

            let so_far = i64::try_from(self.out.len()).unwrap_or(i64::MAX);
            let max_backward = self.window.size.min(so_far);
            if distance <= max_backward {
                if distance <= 0 {
                    // §4: "If a special distance symbol resolves to a zero or
                    // negative value, the stream should be rejected".
                    return Err(BrotliError::Malformed("a distance of zero or less"));
                }
                // §4, and the pseudo-code in §9.3 says it the same way: "if
                // distance code is not zero, and distance is not a static
                // dictionary reference, push distance to the ring buffer of
                // last distances". The dictionary half is the `else` arm
                // below, which reaches no push at all.
                if !repeats_last {
                    self.push_distance(distance);
                }
                if copy > mlen - (self.out.len() - start) {
                    return Err(BrotliError::Malformed(
                        "a copy length ran past the meta-block",
                    ));
                }
                self.copy_backward(distance as usize, copy)?;
            } else {
                let word = self.dictionary_word(distance - max_backward - 1, copy)?;
                if word.len() > mlen - (self.out.len() - start) {
                    return Err(BrotliError::Malformed(
                        "a dictionary word ran past the meta-block",
                    ));
                }
                self.push_literals(&word)?;
            }

            if self.bits.at == before && self.out.len() == produced {
                // A command with a zero-length code for everything and an
                // empty dictionary word consumes nothing and produces nothing.
                // Nothing in RFC 7932 forbids writing one; a decoder that took
                // it at face value would spin forever.
                return Err(BrotliError::Malformed(
                    "a command that consumed no input and produced no output",
                ));
            }
        }
        Ok(())
    }

    fn push_distance(&mut self, distance: i64) {
        self.last = [distance, self.last[0], self.last[1], self.last[2]];
    }

    /// Copies `length` bytes from `distance` back, or as many of them as the
    /// ceiling leaves room for.
    fn copy_backward(&mut self, distance: usize, length: usize) -> Result<(), BrotliError> {
        let fits = length.min(self.limit.saturating_sub(self.out.len()));
        let start = self
            .out
            .len()
            .checked_sub(distance)
            .ok_or(BrotliError::Malformed("a copy reached before the output"))?;
        // §10: "the referenced string may overlap the current position" —
        // <length 5, distance 2> over `XY` has to produce `XYXYX` — so what
        // there is of the string is copied, which doubles it, until there is
        // enough.
        let end = self.out.len() + fits;
        while self.out.len() < end {
            let there = (self.out.len() - start).min(end - self.out.len());
            if there == 0 {
                return Err(BrotliError::Malformed("a copy of nothing behind it"));
            }
            self.out.extend_from_within(start..start + there);
        }
        if fits < length {
            return Err(BrotliError::ExceedsOutputLimit { limit: self.limit });
        }
        Ok(())
    }

    /// §8: a distance past the window names a transformed dictionary word.
    fn dictionary_word(&self, word_id: i64, length: usize) -> Result<Vec<u8>, BrotliError> {
        if !(MIN_DICT_WORD..=MAX_DICT_WORD).contains(&length) {
            return Err(BrotliError::Malformed(
                "a dictionary reference outside the 4..24 length range",
            ));
        }
        let word_id = u32::try_from(word_id)
            .map_err(|_| BrotliError::Malformed("a dictionary word identifier out of range"))?;
        let bits = u32::from(NDBITS[length]);
        let words = 1u32 << bits;
        let index = word_id % words;
        let transform = (word_id >> bits) as usize;
        // §8: "If transform_id is greater than 120 ... the compressed stream
        // should be rejected as invalid."
        if transform >= TRANSFORMS.len() {
            return Err(BrotliError::Malformed("a dictionary transform above 120"));
        }
        let at = DOFFSET[length] as usize + index as usize * length;
        let base = DICTIONARY
            .get(at..at + length)
            .ok_or(BrotliError::Malformed("a dictionary word off the end"))?;
        Ok(apply_transform(base, transform))
    }

    fn read_blocks(&mut self) -> Result<Blocks, BrotliError> {
        let types = read_type_count(&mut self.bits)?;
        if types == 1 {
            return Ok(Blocks::single());
        }
        // §3.3: the block type alphabet is NBLTYPES + 2.
        let type_code = read_prefix_code(&mut self.bits, types + 2)?;
        let count_code = read_prefix_code(&mut self.bits, BLOCK_COUNTS.len())?;
        let remaining = read_block_count(&mut self.bits, &count_code)?;
        if remaining == 0 {
            return Err(BrotliError::Malformed("a first block count of zero"));
        }
        Ok(Blocks {
            types,
            type_code: Some(type_code),
            count_code: Some(count_code),
            current: 0,
            previous: 1,
            remaining,
        })
    }

    /// §7.3's context map: a prefix code, run-length coding for zeros, and an
    /// optional inverse move-to-front pass.
    pub(crate) fn read_context_map(
        &mut self,
        size: usize,
        trees: usize,
    ) -> Result<Vec<u8>, BrotliError> {
        if trees < 2 {
            return Ok(vec![0u8; size]);
        }
        let rlemax = if self.bits.read_bit()? == 0 {
            0u32
        } else {
            1 + self.bits.read_bits(4)?
        };
        let code = read_prefix_code(&mut self.bits, trees + rlemax as usize)?;
        let mut map = Vec::with_capacity(size.min(1 << 16));
        while map.len() < size {
            let symbol = u32::from(code.decode(&mut self.bits)?);
            if symbol == 0 {
                map.push(0);
                continue;
            }
            if symbol <= rlemax {
                // Symbol k repeats a zero (1 << k) to (1 << (k+1)) - 1 times.
                let run = (1usize << symbol) + self.bits.read_bits(symbol)? as usize;
                if run > size - map.len() {
                    return Err(BrotliError::Malformed("a context map run ran past the map"));
                }
                map.resize(map.len() + run, 0);
                continue;
            }
            let value = symbol - rlemax;
            let value = u8::try_from(value)
                .map_err(|_| BrotliError::Malformed("a context map value above 255"))?;
            map.push(value);
        }
        if self.bits.read_bit()? == 1 {
            inverse_move_to_front(&mut map);
        }
        // §7.3: "NTREES must equal the number of different values in the
        // context map", so a value at or above it is a stream that lied.
        if map.iter().any(|&v| usize::from(v) >= trees) {
            return Err(BrotliError::Malformed(
                "a context map named a prefix code that was not declared",
            ));
        }
        Ok(map)
    }
}

/// §4's distance short codes, the NDIRECT block beneath them, and the
/// extra-bit formula beneath that, whose codes have at most `most` extra bits.
///
/// A free function rather than a method because it needs the reader mutably
/// and the ring buffer by value, and the ring buffer is four words of `Copy`.
pub(crate) fn distance_from_symbol(
    bits: &mut Bits<'_>,
    last: &[i64; 4],
    symbol: usize,
    npostfix: u32,
    ndirect: u32,
    most: u32,
) -> Result<i64, BrotliError> {
    if symbol < 16 {
        let (slot, delta) = short_code(symbol);
        let base = *last
            .get(slot)
            .ok_or(BrotliError::Malformed("a distance short code out of range"))?;
        return Ok(base.saturating_add(delta));
    }

    let offset = symbol - 16;
    if offset < ndirect as usize {
        // §4: "the next NDIRECT distance symbols ... represent distances from
        // 1 to NDIRECT", with no extra bits.
        return Ok(offset as i64 + 1);
    }
    let code = (offset - ndirect as usize) as u32;
    let nbits = 1 + (code >> (npostfix + 1));
    // §4: "The maximum number of extra bits is 24", and RFC 9841 §6 makes it
    // 62 under a large window. The alphabet size makes this unreachable from
    // a well-formed header; a malformed one is what the check is for.
    if nbits > most {
        return Err(BrotliError::Malformed(
            "a distance code of more extra bits than its window admits",
        ));
    }
    let extra = bits.read_wide(nbits)?;
    let distance = coded_distance(code, u128::from(extra), nbits, npostfix, ndirect);
    // No symbol of a large window's alphabet reaches past `MAX_LARGE_DISTANCE`
    // and none of a regular one's past 2^29, so this always fits.
    i64::try_from(distance).map_err(|_| BrotliError::Malformed("a distance past 2^63"))
}

/// Which of the last four distances short code `code` counts from, and what it
/// adds: §4's sixteen are four straight references to the ring buffer, then
/// -1, +1, -2, +2, -3, +3 against each of the first two.
pub(crate) fn short_code(code: usize) -> (usize, i64) {
    match code.checked_sub(4) {
        None => (code, 0),
        Some(past) => {
            let step = past % 6;
            let magnitude = (step as i64 / 2) + 1;
            (past / 6, if step % 2 == 0 { -magnitude } else { magnitude })
        }
    }
}

/// §4's formula for the distance `code`, a distance symbol past the NDIRECT
/// block, stands for with `extra` in its `nbits` extra bits.
fn coded_distance(code: u32, extra: u128, nbits: u32, npostfix: u32, ndirect: u32) -> u128 {
    let hcode = code >> npostfix;
    let lcode = code & ((1u32 << npostfix) - 1);
    let base = ((2 + u128::from(hcode & 1)) << nbits) - 4;
    ((base + extra) << npostfix) + u128::from(lcode) + u128::from(ndirect) + 1
}

/// The largest distance `symbol` can represent: its extra bits all ones, or
/// what it says where it has none. A short code stands for a distance another
/// symbol gave, so it reaches nowhere of its own.
fn largest_distance(symbol: u16, npostfix: u32, ndirect: u32) -> u128 {
    let Some(offset) = u32::from(symbol).checked_sub(16) else {
        return 0;
    };
    let Some(code) = offset.checked_sub(ndirect) else {
        return u128::from(offset) + 1;
    };
    let nbits = 1 + (code >> (npostfix + 1));
    coded_distance(code, (1u128 << nbits) - 1, nbits, npostfix, ndirect)
}

/// The sliding window a stream header declares, and what it admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    /// The largest backward distance that is not a dictionary reference:
    /// `(1 << WBITS) - 16`.
    size: i64,
    /// The most extra bits a distance code may have.
    distance_bits: u32,
}

impl Window {
    /// A window of `wbits` bits, 10 to 24, under §4's distance codes.
    fn regular(wbits: u32) -> Window {
        Window {
            size: (1i64 << wbits) - 16,
            distance_bits: MAX_DISTANCE_BITS,
        }
    }

    /// A large window of `wbits` bits, 10 to 62, under RFC 9841 §6's.
    fn large(wbits: u32) -> Window {
        Window {
            distance_bits: MAX_LARGE_DISTANCE_BITS,
            ..Window::regular(wbits)
        }
    }
}

/// §9.1's variable-length window size, and, where the caller `admits_large`
/// windows, RFC 9841 §6's: the pattern §9.1 reserves, a zero bit, and six bits
/// of WBITS.
fn read_window_size(bits: &mut Bits<'_>, admits_large: bool) -> Result<Window, BrotliError> {
    if bits.read_bit()? == 0 {
        return Ok(Window::regular(16));
    }
    let n = bits.read_bits(3)?;
    if n != 0 {
        return Ok(Window::regular(17 + n));
    }
    match bits.read_bits(3)? {
        0 => Ok(Window::regular(17)),
        // §9.1: "Note that bit pattern 0010001 is invalid".
        1 if !admits_large => Err(BrotliError::Malformed("the reserved window-size pattern")),
        1 => {
            if bits.read_bit()? != 0 {
                return Err(BrotliError::Malformed("the reserved window-size pattern"));
            }
            let wbits = bits.read_bits(6)?;
            if !(10..=62).contains(&wbits) {
                return Err(BrotliError::Malformed(
                    "a large window outside 10 to 62 bits",
                ));
            }
            Ok(Window::large(wbits))
        }
        m => Ok(Window::regular(8 + m)),
    }
}

/// §7.3's inverse move-to-front transform, transcribed from the C in the
/// specification.
fn inverse_move_to_front(values: &mut [u8]) {
    let mut mtf = [0u8; 256];
    for (i, slot) in mtf.iter_mut().enumerate() {
        *slot = i as u8;
    }
    for slot in values.iter_mut() {
        let index = usize::from(*slot);
        let value = mtf[index];
        *slot = value;
        let mut i = index;
        while i > 0 {
            mtf[i] = mtf[i - 1];
            i -= 1;
        }
        mtf[0] = value;
    }
}

/// §8's `Ferment`, transcribed from the C in the specification. Returns how
/// many bytes of `word` the call consumed.
fn ferment(word: &mut [u8], at: usize) -> usize {
    let Some(&byte) = word.get(at) else {
        return 1;
    };
    if byte < 192 {
        if (97..=122).contains(&byte) {
            word[at] = byte ^ 32;
        }
        1
    } else if byte < 224 {
        if at + 1 < word.len() {
            word[at + 1] ^= 32;
        }
        2
    } else {
        if at + 2 < word.len() {
            word[at + 2] ^= 5;
        }
        3
    }
}

/// One of Appendix B's 121 transformations: `prefix + T(word) + suffix`.
pub(crate) fn apply_transform(word: &[u8], transform: usize) -> Vec<u8> {
    let Some(&(prefix, elementary, suffix)) = TRANSFORMS.get(transform) else {
        return Vec::new();
    };
    let mut middle: Vec<u8> = match elementary {
        0 => word.to_vec(),
        1 => {
            let mut w = word.to_vec();
            if !w.is_empty() {
                ferment(&mut w, 0);
            }
            w
        }
        2 => {
            let mut w = word.to_vec();
            let mut i = 0usize;
            while i < w.len() {
                i += ferment(&mut w, i);
            }
            w
        }
        // 3..=11 are OmitFirst1..OmitFirst9, 12..=20 are OmitLast1..OmitLast9.
        3..=11 => {
            let k = usize::from(elementary) - 2;
            if word.len() < k {
                Vec::new()
            } else {
                word[k..].to_vec()
            }
        }
        12..=20 => {
            let k = usize::from(elementary) - 11;
            if word.len() < k {
                Vec::new()
            } else {
                word[..word.len() - k].to_vec()
            }
        }
        _ => word.to_vec(),
    };
    let mut out = Vec::with_capacity(prefix.len() + middle.len() + suffix.len());
    out.extend_from_slice(prefix);
    out.append(&mut middle);
    out.extend_from_slice(suffix);
    out
}

/// Appendix B's 121 word transformations, as `(prefix, elementary transform,
/// suffix)`. The elementary transform keeps Appendix B's own numbering: 0
/// Identity, 1 FermentFirst, 2 FermentAll, 3..=11 OmitFirst1..9, 12..=20
/// OmitLast1..9.
///
/// Transcribed from the RFC and checked against it: Appendix B says how to
/// re-encode this table as a byte sequence and publishes that sequence's
/// CRC-32, which `the_transform_table_matches_the_published_crc32` recomputes.
pub(crate) const TRANSFORMS: [(&[u8], u8, &[u8]); 121] = [
    (b"", 0, b""),              // Identity
    (b"", 0, b" "),             // Identity
    (b" ", 0, b" "),            // Identity
    (b"", 3, b""),              // OmitFirst1
    (b"", 1, b" "),             // FermentFirst
    (b"", 0, b" the "),         // Identity
    (b" ", 0, b""),             // Identity
    (b"s ", 0, b" "),           // Identity
    (b"", 0, b" of "),          // Identity
    (b"", 1, b""),              // FermentFirst
    (b"", 0, b" and "),         // Identity
    (b"", 4, b""),              // OmitFirst2
    (b"", 12, b""),             // OmitLast1
    (b", ", 0, b" "),           // Identity
    (b"", 0, b", "),            // Identity
    (b" ", 1, b" "),            // FermentFirst
    (b"", 0, b" in "),          // Identity
    (b"", 0, b" to "),          // Identity
    (b"e ", 0, b" "),           // Identity
    (b"", 0, b"\""),            // Identity
    (b"", 0, b"."),             // Identity
    (b"", 0, b"\">"),           // Identity
    (b"", 0, b"\x0A"),          // Identity
    (b"", 14, b""),             // OmitLast3
    (b"", 0, b"]"),             // Identity
    (b"", 0, b" for "),         // Identity
    (b"", 5, b""),              // OmitFirst3
    (b"", 13, b""),             // OmitLast2
    (b"", 0, b" a "),           // Identity
    (b"", 0, b" that "),        // Identity
    (b" ", 1, b""),             // FermentFirst
    (b"", 0, b". "),            // Identity
    (b".", 0, b""),             // Identity
    (b" ", 0, b", "),           // Identity
    (b"", 6, b""),              // OmitFirst4
    (b"", 0, b" with "),        // Identity
    (b"", 0, b"'"),             // Identity
    (b"", 0, b" from "),        // Identity
    (b"", 0, b" by "),          // Identity
    (b"", 7, b""),              // OmitFirst5
    (b"", 8, b""),              // OmitFirst6
    (b" the ", 0, b""),         // Identity
    (b"", 15, b""),             // OmitLast4
    (b"", 0, b". The "),        // Identity
    (b"", 2, b""),              // FermentAll
    (b"", 0, b" on "),          // Identity
    (b"", 0, b" as "),          // Identity
    (b"", 0, b" is "),          // Identity
    (b"", 18, b""),             // OmitLast7
    (b"", 12, b"ing "),         // OmitLast1
    (b"", 0, b"\x0A\x09"),      // Identity
    (b"", 0, b":"),             // Identity
    (b" ", 0, b". "),           // Identity
    (b"", 0, b"ed "),           // Identity
    (b"", 11, b""),             // OmitFirst9
    (b"", 9, b""),              // OmitFirst7
    (b"", 17, b""),             // OmitLast6
    (b"", 0, b"("),             // Identity
    (b"", 1, b", "),            // FermentFirst
    (b"", 19, b""),             // OmitLast8
    (b"", 0, b" at "),          // Identity
    (b"", 0, b"ly "),           // Identity
    (b" the ", 0, b" of "),     // Identity
    (b"", 16, b""),             // OmitLast5
    (b"", 20, b""),             // OmitLast9
    (b" ", 1, b", "),           // FermentFirst
    (b"", 1, b"\""),            // FermentFirst
    (b".", 0, b"("),            // Identity
    (b"", 2, b" "),             // FermentAll
    (b"", 1, b"\">"),           // FermentFirst
    (b"", 0, b"=\""),           // Identity
    (b" ", 0, b"."),            // Identity
    (b".com/", 0, b""),         // Identity
    (b" the ", 0, b" of the "), // Identity
    (b"", 1, b"'"),             // FermentFirst
    (b"", 0, b". This "),       // Identity
    (b"", 0, b","),             // Identity
    (b".", 0, b" "),            // Identity
    (b"", 1, b"("),             // FermentFirst
    (b"", 1, b"."),             // FermentFirst
    (b"", 0, b" not "),         // Identity
    (b" ", 0, b"=\""),          // Identity
    (b"", 0, b"er "),           // Identity
    (b" ", 2, b" "),            // FermentAll
    (b"", 0, b"al "),           // Identity
    (b" ", 2, b""),             // FermentAll
    (b"", 0, b"='"),            // Identity
    (b"", 2, b"\""),            // FermentAll
    (b"", 1, b". "),            // FermentFirst
    (b" ", 0, b"("),            // Identity
    (b"", 0, b"ful "),          // Identity
    (b" ", 1, b". "),           // FermentFirst
    (b"", 0, b"ive "),          // Identity
    (b"", 0, b"less "),         // Identity
    (b"", 2, b"'"),             // FermentAll
    (b"", 0, b"est "),          // Identity
    (b" ", 1, b"."),            // FermentFirst
    (b"", 2, b"\">"),           // FermentAll
    (b" ", 0, b"='"),           // Identity
    (b"", 1, b","),             // FermentFirst
    (b"", 0, b"ize "),          // Identity
    (b"", 2, b"."),             // FermentAll
    (b"\xC2\xA0", 0, b""),      // Identity
    (b" ", 0, b","),            // Identity
    (b"", 1, b"=\""),           // FermentFirst
    (b"", 2, b"=\""),           // FermentAll
    (b"", 0, b"ous "),          // Identity
    (b"", 2, b", "),            // FermentAll
    (b"", 1, b"='"),            // FermentFirst
    (b" ", 1, b","),            // FermentFirst
    (b" ", 2, b"=\""),          // FermentAll
    (b" ", 2, b", "),           // FermentAll
    (b"", 2, b","),             // FermentAll
    (b"", 2, b"("),             // FermentAll
    (b"", 2, b". "),            // FermentAll
    (b" ", 2, b"."),            // FermentAll
    (b"", 2, b"='"),            // FermentAll
    (b" ", 2, b". "),           // FermentAll
    (b" ", 1, b"=\""),          // FermentFirst
    (b" ", 2, b"='"),           // FermentAll
    (b" ", 1, b"='"),           // FermentFirst
];

/// §7.1's `Lut0`: the UTF8 context mode's table for the most recent byte.
const LUT0: [u8; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    8, 12, 16, 12, 12, 20, 12, 16, 24, 28, 12, 12, 32, 12, 36, 12, 44, 44, 44, 44, 44, 44, 44, 44,
    44, 44, 32, 32, 24, 40, 28, 12, 12, 48, 52, 52, 52, 48, 52, 52, 52, 48, 52, 52, 52, 52, 52, 48,
    52, 52, 52, 52, 52, 48, 52, 52, 52, 52, 52, 24, 12, 28, 12, 12, 12, 56, 60, 60, 60, 56, 60, 60,
    60, 56, 60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 24, 12, 28, 12, 0,
    0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1,
    0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1,
    2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3,
    2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3,
];

/// §7.1's `Lut1`: the UTF8 context mode's table for the byte before that.
const LUT1: [u8; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1,
    1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1,
    1, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 1, 1, 1, 1, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
];

/// §7.1's `Lut2`: the Signed context mode's table, used for both bytes.
const LUT2: [u8; 256] = [
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4,
    4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4,
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7,
];

#[cfg(test)]
mod tests;
