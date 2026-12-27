//! Own Brotli encoder (RFC 7932): what a `/BrotliDecode` stream is written
//! with.
//!
//! Feature documentation: `docs/features/filters.md`.
//!
//! [`brotli_compress`] cuts its input into meta-blocks of at most
//! [`META_BLOCK`] bytes and writes each in three moves: a **parse** into
//! commands, literals and then a copy ([`Command`], `parse.rs`); a **plan** of
//! the prefix codes that price them least (`plan.rs`) — block types where the
//! symbols change (§6), literal and distance codes chosen by context (§7), and
//! the distance alphabet's two parameters (§4); and the bits (§9). A meta-block
//! the plan does not make smaller is written uncompressed.
//!
//! What a level ([`BrotliLevel`]) sets is how far the parse looks and how much
//! of the format the plan uses. Every level's copies reach up to 4 MiB back,
//! and the two slower ones' into the static dictionary too (§8).
//!
//! **Prices are integers.** Every choice above is made on a cost in bits, and
//! a cost is a logarithm of a count. The logarithms come from a table worked
//! out by squaring integers (`prices.rs`'s), so a stream's bytes are a function
//! of its input and level on every target (ruling 4).
//!
//! Correctness is checked against this crate's own decoder, as the deflate
//! encoder's is against its inflate: what the round trip cannot catch is a
//! misreading of the format both share, and the decoder is held to streams it
//! did not make (`tests/brotli_vectors.rs`).

use std::ops::Range;

use crate::brotli::{short_code, COPY_LENGTHS, INSERT_AND_COPY, INSERT_LENGTHS};
use crate::deflate::Sink;
use crate::prices::{Log, BIT};

mod parse;
mod plan;
#[cfg(test)]
mod tests;

use parse::{Chains, Parser, Prices};
use plan::Plan;

/// The most input bytes a meta-block covers. Its prefix codes are its own, so
/// this is how far a code may be stretched over input it does not suit, and
/// what the densest level's tables are sized by.
const META_BLOCK: usize = 1 << 18;
/// The widest window a stream is written with, in bits (§9.1): 4 MiB less 16
/// bytes, what a decoder must keep of its output.
const MAX_WINDOW_BITS: u32 = 22;
/// The input, in whole meta-blocks, that [`Chains`] is started over after: it
/// holds positions as 32-bit offsets.
const SPAN: usize = 1 << 30;
/// How many times the densest level parses a meta-block again at the prices
/// the parse before it left.
const PASSES: usize = 2;

/// How hard [`brotli_compress`] works for a smaller stream. The format has no
/// levels of its own; every one of them writes streams any decoder reads.
///
/// ```
/// use tinker_pdf_filters::{brotli_compress, brotli_decode, BrotliLevel, Limits};
///
/// let table: String = (0..200).map(|row| format!("row {row} of the table\n")).collect();
/// let sizes = BrotliLevel::ALL.map(|level| {
///     let stream = brotli_compress(table.as_bytes(), level);
///     let read = brotli_decode(&stream, &Limits::new(1 << 16));
///     assert_eq!(read.as_deref(), Ok(table.as_bytes()));
///     stream.len()
/// });
/// // The fastest writes the largest of the three.
/// assert!(sizes[0] > sizes[1] && sizes[1] >= sizes[2]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrotliLevel {
    /// Greedy over a short chain of candidates, with one prefix code of each
    /// kind a meta-block. For output written once and read once.
    Fast,
    /// A longer chain, the static dictionary, and a copy given up for a
    /// better one up to four bytes on; block types and contexts where they
    /// save. For documents, written once and read many times.
    Ratio,
    /// `Ratio`'s commands, and then the ones that cost least at the prices
    /// those left, over every position and twice over: many times slower than
    /// `Ratio`, for the smallest streams this encoder writes.
    Dense,
}

impl BrotliLevel {
    /// Every level, the fastest first.
    pub const ALL: [BrotliLevel; 3] = [Self::Fast, Self::Ratio, Self::Dense];

    const fn params(self) -> Params {
        match self {
            Self::Fast => Params {
                chain: 4,
                nice: 32,
                short_codes: 2,
                delays: 0,
                adapts: false,
                dense: false,
            },
            Self::Ratio => Params {
                chain: 48,
                nice: 160,
                short_codes: 10,
                delays: 4,
                adapts: true,
                dense: false,
            },
            Self::Dense => Params {
                chain: 128,
                nice: 256,
                short_codes: 16,
                delays: 4,
                adapts: true,
                dense: true,
            },
        }
    }
}

/// A level's numbers.
#[derive(Clone, Copy)]
struct Params {
    /// The candidates a position tries.
    chain: usize,
    /// The copy length that ends a search, and that is taken as it stands.
    nice: usize,
    /// How many of §4's sixteen short codes a position tries.
    short_codes: usize,
    /// How many times a copy waits for a better one a byte on.
    delays: usize,
    /// Whether copies are looked for in the static dictionary, and a
    /// meta-block may have block types, contexts and distance parameters of
    /// its own.
    adapts: bool,
    /// Whether the commands are parsed again at their own prices.
    dense: bool,
}

/// `input` as one Brotli stream (RFC 7932) at `level`.
///
/// The stream stands alone: a window no wider than the input asks for, up to
/// 4 MiB, and no dictionary but the format's own.
#[must_use]
pub fn brotli_compress(input: &[u8], level: BrotliLevel) -> Vec<u8> {
    compress(input, level.params(), SPAN)
}

/// [`brotli_compress`], starting the chains over each `span` bytes, a whole
/// number of meta-blocks.
fn compress(input: &[u8], params: Params, span: usize) -> Vec<u8> {
    let window_bits = window_bits(input.len());
    let mut encoder = Encoder {
        input,
        params,
        window: (1 << window_bits) - 16,
        chains: Chains::new(input.len(), window_bits),
        ring: Ring::START,
        log: Log::table(),
        sink: Sink::default(),
    };
    // §9.1's WBITS, for the widths `window_bits` chooses among.
    match window_bits {
        16 => encoder.sink.put(0, 1),
        bits => encoder.sink.put(1 | (bits - 17) << 1, 4),
    }
    let mut ended = false;
    let mut at = 0;
    while at < input.len() {
        if at % span == 0 {
            encoder.chains.restart(at);
        }
        let end = input.len().min(at + META_BLOCK);
        ended = encoder.meta_block(at..end, end == input.len());
        at = end;
    }
    if !ended {
        // §9.2: ISLAST and ISLASTEMPTY.
        encoder.sink.put(0b11, 2);
    }
    encoder.sink.align();
    encoder.sink.out
}

/// The narrowest window that covers `len` bytes, or the widest there is, of
/// those §9.1 writes in at most four bits.
fn window_bits(len: usize) -> u32 {
    (16..MAX_WINDOW_BITS)
        .filter(|&bits| bits != 17)
        .find(|&bits| len <= (1 << bits) - 16)
        .unwrap_or(MAX_WINDOW_BITS)
}

struct Encoder<'a> {
    input: &'a [u8],
    params: Params,
    /// The farthest a copy reaches back.
    window: usize,
    chains: Chains,
    /// The last distances at the end of what is written.
    ring: Ring,
    log: Log,
    sink: Sink,
}

/// A meta-block's commands and their codes, written after a sink's odd bits.
struct Coded {
    commands: Vec<Command>,
    plan: Plan,
    sink: Sink,
}

impl Encoder<'_> {
    /// Writes `range` of the input as one meta-block, and says whether it
    /// ends the stream: what `last` asks, but for an uncompressed one, which
    /// cannot (§9.2).
    fn meta_block(&mut self, range: Range<usize>, last: bool) -> bool {
        self.chains.enter(self.input, range.clone());
        let parser = Parser {
            input: self.input,
            range: range.clone(),
            params: self.params,
            window: self.window,
            chains: &self.chains,
            log: self.log,
        };
        let mut best = self.coded(&range, last, parser.parse(self.ring));
        if self.params.dense {
            let copies = parser.copies();
            for _ in 0..PASSES {
                let prices = Prices::new(self.log, self.input, &range, &best.commands, &best.plan);
                let commands = parser.cheapest(self.ring, &prices, &copies);
                let again = self.coded(&range, last, commands);
                if again.sink.len() >= best.sink.len() {
                    break;
                }
                best = again;
            }
        }

        // An uncompressed meta-block's header and its fill to a byte are at
        // most 32 bits.
        let written = best.sink.len() - u64::from(self.sink.bits.count);
        if written < 8 * range.len() as u64 + 32 {
            for copied in best.commands.iter().filter_map(|command| command.copy) {
                self.ring = self.ring.after(&copied);
            }
            self.sink.out.append(&mut best.sink.out);
            self.sink.bits = best.sink.bits;
            return last;
        }
        meta_block_header(range.len(), false, true, &mut self.sink);
        self.sink.align();
        self.sink.out.extend_from_slice(&self.input[range]);
        false
    }

    /// `range` in `commands`, written.
    fn coded(&self, range: &Range<usize>, last: bool, commands: Vec<Command>) -> Coded {
        let plan = Plan::new(
            self.log,
            self.input,
            range.start,
            &commands,
            self.params.adapts,
        );
        let mut sink = Sink {
            out: Vec::new(),
            bits: self.sink.bits,
        };
        meta_block_header(range.len(), last, false, &mut sink);
        plan.write(self.log, self.input, range.start, &commands, &mut sink);
        Coded {
            commands,
            plan,
            sink,
        }
    }
}

/// §9.2's fields up to ISUNCOMPRESSED, for a meta-block of `len` bytes.
fn meta_block_header(len: usize, last: bool, uncompressed: bool, to: &mut Sink) {
    to.put(u32::from(last), 1);
    if last {
        // ISLASTEMPTY.
        to.put(0, 1);
    }
    let len = len as u32 - 1;
    let nibbles = (u32::BITS - len.leading_zeros()).div_ceil(4).max(4);
    to.put(nibbles - 4, 2);
    to.put(len, 4 * nibbles);
    if !last {
        to.put(u32::from(uncompressed), 1);
    }
}

// ---- commands ---------------------------------------------------------------

/// Literals, then a copy (§2). The meta-block's last command may have no copy.
#[derive(Clone, Copy, Debug)]
struct Command {
    insert: u32,
    copy: Option<Copied>,
}

/// A command's copy, from the output or the static dictionary.
#[derive(Clone, Copy, Debug)]
struct Copied {
    /// The copy length it is coded with: the bytes, or the dictionary word's.
    length: u32,
    /// The bytes it writes.
    bytes: u32,
    /// §4's distance: back into the output, or past it into the dictionary.
    distance: u32,
    /// The short code that stands for the distance.
    code: Option<u8>,
    /// Whether the distance is past the output.
    dictionary: bool,
}

impl Copied {
    /// `bytes` out of the output, `distance` back.
    fn back(bytes: usize, distance: u32, code: Option<u8>) -> Copied {
        Copied {
            length: bytes as u32,
            bytes: bytes as u32,
            distance,
            code,
            dictionary: false,
        }
    }
}

/// §4's ring of the last four distances, the most recent first.
#[derive(Clone, Copy)]
struct Ring([u32; 4]);

impl Ring {
    /// What it holds at the start of a stream.
    const START: Ring = Ring([4, 11, 15, 16]);

    /// The distance short code `code` stands for, unless that is no distance.
    fn distance(self, code: usize) -> Option<u32> {
        let (slot, delta) = short_code(code);
        let distance = i64::from(self.0[slot]) + delta;
        u32::try_from(distance)
            .ok()
            .filter(|&distance| distance > 0)
    }

    /// The first short code that stands for `distance`.
    fn code(self, distance: u32) -> Option<u8> {
        (0..16u8).find(|&code| self.distance(usize::from(code)) == Some(distance))
    }

    /// What it holds after `copied`: a repeat of the last distance and a
    /// dictionary reference are not entered (§4).
    fn after(self, copied: &Copied) -> Ring {
        if copied.code == Some(0) || copied.dictionary {
            return self;
        }
        let [a, b, c, _] = self.0;
        Ring([copied.distance, a, b, c])
    }
}

/// The code of `length` in §5's insert or copy length alphabet, and its extra
/// bits: their value and their count.
fn length_code(table: &[(u32, u32); 24], length: u32) -> (usize, (u32, u32)) {
    let code = table.partition_point(|&(_, first)| first <= length) - 1;
    let (extra, first) = table[code];
    (code, (length - first, extra))
}

/// Whether §5 has a symbol for these insert and copy length codes that
/// implies the last distance.
fn implied(insert: usize, copy: usize) -> bool {
    insert < 8 && copy < 16
}

/// §5's symbol for an insert length code and a copy length code: where
/// `repeats`, which asks [`implied`], the one that implies the last distance.
fn command_symbol(insert: usize, copy: usize, repeats: bool) -> usize {
    let cell = INSERT_AND_COPY
        .iter()
        .position(|&(insert_from, copy_from, implicit)| {
            implicit == repeats
                && usize::from(insert_from) == insert & !7
                && usize::from(copy_from) == copy & !7
        });
    cell.unwrap_or(0) * 64 + ((insert & 7) << 3) + (copy & 7)
}

/// A command as its symbols are written (§9.3).
struct Lowered {
    symbol: usize,
    /// Its insert length's extra bits and its copy length's, each a value and
    /// a count.
    extra: [(u32, u32); 2],
    /// The copy whose distance is sent, and its context (§7.2).
    distance: Option<(Copied, usize)>,
}

impl Command {
    /// The bytes it writes.
    fn len(&self) -> usize {
        (self.insert + self.copy.map_or(0, |copied| copied.bytes)) as usize
    }

    fn lowered(&self) -> Lowered {
        let (insert, insert_extra) = length_code(&INSERT_LENGTHS, self.insert);
        let Some(copied) = self.copy else {
            // §9.3: the literals end the meta-block, so the copy length is
            // read and ignored, and no distance is read.
            return Lowered {
                symbol: command_symbol(insert, 0, implied(insert, 0)),
                extra: [insert_extra, (0, 0)],
                distance: None,
            };
        };
        let (copy, copy_extra) = length_code(&COPY_LENGTHS, copied.length);
        let repeats = copied.code == Some(0) && implied(insert, copy);
        let context = copied.length.clamp(2, 5) as usize - 2;
        Lowered {
            symbol: command_symbol(insert, copy, repeats),
            extra: [insert_extra, copy_extra],
            distance: (!repeats).then_some((copied, context)),
        }
    }
}

/// The distance alphabet's parameters (§4): NPOSTFIX and NDIRECT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Distances {
    postfix: u32,
    direct: u32,
}

impl Distances {
    const PLAIN: Distances = Distances {
        postfix: 0,
        direct: 0,
    };

    /// §3.3: the alphabet's symbols.
    fn alphabet(self) -> usize {
        16 + self.direct as usize + (48 << self.postfix)
    }

    /// The symbol `copied`'s distance is sent as, and its extra bits: their
    /// value and their count.
    fn symbol(self, copied: &Copied) -> (usize, (u32, u32)) {
        match copied.code {
            Some(code) => (usize::from(code), (0, 0)),
            None => self.long(copied.distance),
        }
    }

    /// [`Distances::symbol`] of a distance without a short code: §4's formula
    /// read backwards.
    fn long(self, distance: u32) -> (usize, (u32, u32)) {
        let Some(past) = (distance - 1).checked_sub(self.direct) else {
            return (15 + distance as usize, (0, 0));
        };
        let low = past & ((1 << self.postfix) - 1);
        let value = (past >> self.postfix) + 4;
        let bits = value.ilog2() - 1;
        let high = 2 * (bits - 1) + ((value >> bits) & 1);
        let symbol = 16 + self.direct + ((high << self.postfix) | low);
        (symbol as usize, (value & ((1 << bits) - 1), bits))
    }

    /// The parameters `sent`'s distances cost least under: of §9.2's four
    /// NPOSTFIX the cheapest with no direct distances, and of its sixteen
    /// NDIRECT the cheapest with that.
    fn cheapest(log: Log, sent: &[(Copied, usize)]) -> Distances {
        let price = |distances: &Distances| {
            let mut counts = vec![0u32; distances.alphabet()];
            let mut extra = 0;
            for (copied, _) in sent {
                let (symbol, (_, bits)) = distances.symbol(copied);
                counts[symbol] += 1;
                extra += u64::from(bits);
            }
            log.alone(&counts) + extra * BIT
        };
        let of = |postfix: u32, direct: u32| Distances {
            postfix,
            direct: direct << postfix,
        };
        let postfix = (0..4).min_by_key(|&postfix| price(&of(postfix, 0)));
        let postfix = postfix.unwrap_or(0);
        let direct = (0..16).min_by_key(|&direct| price(&of(postfix, direct)));
        of(postfix, direct.unwrap_or(0))
    }
}
