//! The prefix codes a meta-block is written in, and the writing of them:
//! §9.2's header, block by block and context by context, chosen on prices.

use std::sync::LazyLock;

use crate::brotli::{alphabet_bits, ContextMode, BLOCK_COUNTS, CODE_LENGTH_ORDER};
use crate::deflate::{canonical, code_lengths, Code};

use super::{Command, Copied, Distances, Sink};

/// The insert-and-copy alphabet's symbols (§5).
const COMMANDS: usize = 704;
/// The contexts a literal has, and a distance (§7.1, §7.2).
pub(super) const LITERAL_CONTEXTS: usize = 64;
const DISTANCE_CONTEXTS: usize = 4;
/// The most prefix codes a category may have (§9.2).
const MAX_TREES: usize = 256;
/// The most block types a split leaves: past it two merge whatever it costs,
/// which bounds the pairs a merge has to price.
const MAX_TYPES: usize = 32;
/// The symbols of the pieces a split starts from.
const PIECE: usize = 512;

// ---- prices -----------------------------------------------------------------

/// One bit, in the fixed point prices are counted in.
pub(super) const BIT: u64 = 1 << 16;
/// The bits of a count, below its first, that a logarithm reads.
const LOG_BITS: u32 = 10;

/// `log2(1 + i / 2^LOG_BITS)` for each `i`, a binary digit at a time: a
/// number in [1, 2) squared is in [1, 4), and the next digit of its logarithm
/// is whether it reached 2.
static LOG2: LazyLock<[u32; 1 << LOG_BITS]> = LazyLock::new(|| {
    core::array::from_fn(|i| {
        let mut x = ((1u64 << LOG_BITS) + i as u64) << (30 - LOG_BITS);
        let mut digits = 0;
        for _ in 0..BIT.trailing_zeros() {
            x = (x * x) >> 30;
            digits <<= 1;
            if x >= 1 << 31 {
                x >>= 1;
                digits |= 1;
            }
        }
        digits
    })
});

/// Base-two logarithms in [`BIT`]ths.
#[derive(Clone, Copy)]
pub(super) struct Log(&'static [u32; 1 << LOG_BITS]);

impl Log {
    pub(super) fn table() -> Log {
        Log(&LOG2)
    }

    /// `log2(count)`, a count of none taken for one.
    pub(super) fn of(self, count: u32) -> u64 {
        let top = count.max(1).ilog2();
        let mantissa = (u64::from(count) << LOG_BITS) >> top;
        let fraction = self.0[mantissa as usize & ((1 << LOG_BITS) - 1)];
        u64::from(top) * BIT + u64::from(fraction)
    }

    /// What `counts` symbols cost at their entropy.
    pub(super) fn entropy(self, counts: &[u32]) -> u64 {
        let whole = self.of(counts.iter().sum());
        counts
            .iter()
            .filter(|&&count| count > 0)
            .map(|&count| u64::from(count) * (whole - self.of(count)))
            .sum()
    }

    /// What symbols written `counts` times cost under a prefix code of their
    /// own: the code, sent as §3.4 or §3.5 send it, and every symbol in it.
    /// Each count comes after how many symbols that are never written, of the
    /// `size` there are.
    ///
    /// Worked from the counts' entropy, a code word being at least one bit,
    /// rather than from the code [`Prefix`] makes, which costs a sort. The two
    /// differ by little, and nothing but choices are made on this.
    fn price(self, counts: impl Iterator<Item = (u32, u32)> + Clone, size: usize) -> u64 {
        let (mut total, mut used, mut most) = (0u32, 0u32, 0u32);
        for (_, count) in counts.clone() {
            total += count;
            used += u32::from(count > 0);
            most = most.max(count);
        }
        let width = u64::from(alphabet_bits(size));
        let simple = |symbols: u64| (4 + symbols * width) * BIT;
        let bits = u64::from(total) * BIT;
        match used {
            0 => return 0,
            1 => return simple(1),
            2 => return simple(2) + bits,
            3 => return simple(3) + 2 * bits - u64::from(most) * BIT,
            _ => {}
        }
        let whole = self.of(total);
        let mut price = 0;
        // The code's lengths, as the counts of the symbols that send them.
        let mut sent = [0u32; 18];
        let mut zeros = 0u32;
        for (gap, count) in counts {
            zeros += gap;
            if count == 0 {
                zeros += 1;
                continue;
            }
            while zeros >= 3 {
                sent[17] += 1;
                price += 3 * BIT;
                zeros >>= 3;
            }
            sent[0] += zeros;
            zeros = 0;
            let bits = whole - self.of(count);
            price += u64::from(count) * bits.max(BIT);
            sent[((bits + BIT / 2) / BIT).clamp(1, 15) as usize] += 1;
        }
        // The code that sends them states most of its eighteen lengths in two
        // bits each.
        price + self.entropy(&sent) + 32 * BIT
    }

    /// [`Log::price`] of a whole alphabet's counts.
    pub(super) fn alone(self, counts: &[u32]) -> u64 {
        self.price(counts.iter().map(|&count| (0, count)), counts.len())
    }
}

/// An alphabet as a category's codes see it: the symbols of it that are
/// written, numbered from zero, so that a histogram is as long as they are
/// many.
pub(super) struct Alphabet {
    log: Log,
    /// The alphabet's symbols, those never written with them.
    size: usize,
    /// Each symbol written.
    symbols: Vec<u16>,
    /// How many symbols are never written before each of those.
    gaps: Vec<u32>,
}

impl Alphabet {
    /// The part `written` uses of an alphabet of `size`, and `written`'s
    /// symbols by their numbers in it.
    pub(super) fn new(log: Log, written: &[u16], size: usize) -> (Alphabet, Vec<u16>) {
        let mut number = vec![u16::MAX; size];
        for &symbol in written {
            number[usize::from(symbol)] = 0;
        }
        let mut symbols: Vec<u16> = Vec::new();
        let mut gaps = Vec::new();
        for (symbol, number) in number.iter_mut().enumerate() {
            if *number == 0 {
                *number = symbols.len() as u16;
                let next = symbols.last().map_or(0, |&last| usize::from(last) + 1);
                gaps.push((symbol - next) as u32);
                symbols.push(symbol as u16);
            }
        }
        let numbered = written
            .iter()
            .map(|&symbol| number[usize::from(symbol)])
            .collect();
        let alphabet = Alphabet {
            log,
            size,
            symbols,
            gaps,
        };
        (alphabet, numbered)
    }

    pub(super) fn histogram(&self, counts: Vec<u32>) -> Histogram {
        let price = self.price(counts.iter().copied());
        Histogram { counts, price }
    }

    fn price(&self, counts: impl Iterator<Item = u32> + Clone) -> u64 {
        self.log
            .price(self.gaps.iter().copied().zip(counts), self.size)
    }

    /// What one code for both saves over a code for each.
    fn saving(&self, a: &Histogram, b: &Histogram) -> i64 {
        let together = self.price(a.counts.iter().zip(&b.counts).map(|(a, b)| a + b));
        (a.price + b.price) as i64 - together as i64
    }

    /// How often `histogram` counts each symbol of the whole alphabet.
    pub(super) fn counts(&self, histogram: &Histogram) -> Vec<u32> {
        let mut counts = vec![0; self.size];
        for (&symbol, &count) in self.symbols.iter().zip(&histogram.counts) {
            counts[usize::from(symbol)] = count;
        }
        counts
    }
}

/// How often each of an [`Alphabet`]'s symbols is written, and what that costs
/// under a code of its own.
#[derive(Clone)]
pub(super) struct Histogram {
    pub(super) counts: Vec<u32>,
    pub(super) price: u64,
}

impl Histogram {
    fn is_empty(&self) -> bool {
        self.counts.iter().all(|&count| count == 0)
    }

    /// Takes `other` in, `saved` being what one code for both saves.
    fn absorb(&mut self, other: &Histogram, saved: i64) {
        add(&mut self.counts, &other.counts);
        self.price = ((self.price + other.price) as i64 - saved) as u64;
    }
}

fn add(counts: &mut [u32], more: &[u32]) {
    for (count, more) in counts.iter_mut().zip(more) {
        *count += more;
    }
}

/// `of` added up, all as long as the first.
pub(super) fn sum<'a>(mut of: impl Iterator<Item = &'a Vec<u32>>) -> Vec<u32> {
    let mut counts = of.next().cloned().unwrap_or_default();
    of.for_each(|more| add(&mut counts, more));
    counts
}

/// Merges `histograms` pair by pair, the pair that saves most first, while a
/// merge saves anything or more than `most` are left. Gives each one's
/// cluster, numbered in the order they first appear, and the clusters.
///
/// One that counts nothing has no say: it goes with the one before it, which
/// is what sends a context map in the fewest runs.
pub(super) fn cluster(
    alphabet: &Alphabet,
    histograms: Vec<Histogram>,
    most: usize,
) -> (Vec<usize>, Vec<Histogram>) {
    let mut place: Vec<Option<usize>> = Vec::with_capacity(histograms.len());
    let mut left: Vec<Option<Histogram>> = Vec::new();
    for histogram in histograms {
        if histogram.is_empty() {
            place.push(None);
        } else {
            place.push(Some(left.len()));
            left.push(Some(histogram));
        }
    }

    // What each pair saves, in the row of the earlier one, and of each row
    // the pair that saves most.
    let count = left.len();
    let mut saves = vec![None; count * count];
    let row = |saves: &[Option<i64>], at: usize| -> Option<(i64, usize)> {
        let saves = saves[at * count..(at + 1) * count].iter().enumerate();
        saves
            .filter_map(|(other, saved)| saved.map(|saved| (saved, other)))
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
    };
    let saving = |a: &Option<Histogram>, b: &Option<Histogram>| {
        Some(alphabet.saving(a.as_ref()?, b.as_ref()?))
    };
    for at in 0..count {
        for other in at + 1..count {
            saves[at * count + other] = saving(&left[at], &left[other]);
        }
    }
    let mut best: Vec<Option<(i64, usize)>> = (0..count).map(|at| row(&saves, at)).collect();
    let mut remaining = count;
    while let Some((saved, at, other)) = best
        .iter()
        .enumerate()
        .filter_map(|(at, best)| best.map(|(saved, other)| (saved, at, other)))
        .reduce(|a, b| if b.0 > a.0 { b } else { a })
    {
        if saved <= 0 && remaining <= most {
            break;
        }
        let absorbed = left[other].take();
        if let (Some(kept), Some(absorbed)) = (left[at].as_mut(), &absorbed) {
            kept.absorb(absorbed, saved);
        }
        for slot in place.iter_mut().filter(|slot| **slot == Some(other)) {
            *slot = Some(at);
        }
        remaining -= 1;
        for one in 0..count {
            // The absorbed one is in no pair now, and the merged one's are
            // priced again.
            let pair = |a: usize, b: usize| a.min(b) * count + a.max(b);
            saves[pair(one, other)] = None;
            if one != at {
                saves[pair(one, at)] = saving(&left[one], &left[at]);
            }
        }
        for (one, best) in best.iter_mut().enumerate() {
            let stale = best.is_some_and(|(_, partner)| partner == at || partner == other);
            if stale || one == at || one == other {
                *best = row(&saves, one);
            } else if let (true, Some(saved)) = (one < at, saves[one * count + at]) {
                if best.is_none_or(|(most, _)| saved > most) {
                    *best = Some((saved, at));
                }
            }
        }
    }

    let mut number: Vec<Option<usize>> = vec![None; count];
    let mut clusters = Vec::new();
    let mut last = 0;
    let assigned = place
        .into_iter()
        .map(|slot| {
            if let Some(slot) = slot {
                last = *number[slot].get_or_insert_with(|| {
                    clusters.extend(left[slot].take());
                    clusters.len() - 1
                });
            }
            last
        })
        .collect();
    (assigned, clusters)
}

// ---- prefix codes -----------------------------------------------------------

/// The longest prefix code word (§3.5).
const MAX_CODE_BITS: usize = 15;
/// The longest word of the code that sends code lengths (§3.5).
const MAX_LENGTH_BITS: usize = 5;
/// §3.5's words for the lengths of that code, 0 to 5, each word's first bit
/// its lowest, and their widths.
const LENGTH_LENGTHS: [(u32, u32); 6] = [
    (0b00, 2),
    (0b0111, 4),
    (0b011, 3),
    (0b10, 2),
    (0b01, 2),
    (0b1111, 4),
];

/// A prefix code, as its symbols are written: the only symbol of a code of
/// one takes no bits (§3.4).
pub(super) struct Prefix(Vec<Code>);

impl Prefix {
    /// The code `counts` cost least in, sent.
    pub(super) fn write(counts: &[u32], to: &mut Sink) -> Prefix {
        let width = alphabet_bits(counts.len());
        let mut codes = vec![(0, 0); counts.len()];
        let mut used: Vec<usize> = (0..counts.len()).filter(|&at| counts[at] > 0).collect();
        if used.len() < 2 {
            // One symbol; where none is written, any.
            to.put(0b0001, 4);
            to.put(used.first().map_or(0, |&at| at as u32), width);
            return Prefix(codes);
        }
        let lengths = code_lengths(counts, MAX_CODE_BITS);
        canonical(&lengths, &mut codes);
        if used.len() <= 4 {
            // §3.4: the symbols, from the shortest word to the longest.
            used.sort_by_key(|&at| (lengths[at], at));
            to.put(1, 2);
            to.put(used.len() as u32 - 1, 2);
            for &symbol in &used {
                to.put(symbol as u32, width);
            }
            if used.len() == 4 {
                to.put(u32::from(lengths[used[0]] == 1), 1);
            }
        } else {
            write_lengths(&lengths, to);
        }
        Prefix(codes)
    }

    pub(super) fn put(&self, symbol: usize, to: &mut Sink) {
        to.code(self.0[symbol]);
    }
}

/// §3.5's complex form: `lengths` run-length coded, in a code of its own.
fn write_lengths(lengths: &[u8], to: &mut Sink) {
    let sent = length_symbols(lengths);
    let mut counts = [0u32; 18];
    for &(symbol, _) in &sent {
        counts[usize::from(symbol)] += 1;
    }
    let mut codes = [(0, 0); 18];
    let mut lengths = vec![0u8; 18];
    let alone = counts.iter().filter(|&&count| count > 0).count() == 1;
    if alone {
        // Its length says which symbol it is and nothing else.
        for (length, &count) in lengths.iter_mut().zip(&counts) {
            *length = if count > 0 { 3 } else { 0 };
        }
    } else {
        lengths = code_lengths(&counts, MAX_LENGTH_BITS);
        canonical(&lengths, &mut codes);
    }
    let in_order = CODE_LENGTH_ORDER.map(|symbol| lengths[symbol]);
    let skip = match in_order {
        [0, 0, 0, ..] => 3,
        [0, 0, ..] => 2,
        _ => 0,
    };
    // A reader stops where the code is full, which a code of one symbol
    // never is.
    let last = in_order.iter().rposition(|&length| length > 0);
    let end = match last {
        Some(last) if !alone => last + 1,
        _ => 18,
    };
    to.put(skip as u32, 2);
    for &length in &in_order[skip..end] {
        let (word, width) = LENGTH_LENGTHS[usize::from(length)];
        to.put(word, width);
    }
    for (symbol, extra) in sent {
        to.code(codes[usize::from(symbol)]);
        if symbol >= 16 {
            to.put(u32::from(extra), u32::from(symbol) - 14);
        }
    }
}

/// `lengths`, up to the last that is not zero, as §3.5's code-length symbols
/// and the values of their extra bits: 16 repeats the last length that was
/// not zero, and 17 a zero.
pub(super) fn length_symbols(lengths: &[u8]) -> Vec<(u8, u8)> {
    let end = lengths
        .iter()
        .rposition(|&length| length > 0)
        .map_or(0, |at| at + 1);
    let mut out = Vec::new();
    // §3.5: what a 16 repeats before any length is read.
    let mut before = 8;
    let mut at = 0;
    while at < end {
        let length = lengths[at];
        let mut left = lengths[at..end]
            .iter()
            .take_while(|&&next| next == length)
            .count();
        at += left;
        if length != 0 && length != before {
            out.push((length, 0));
            before = length;
            left -= 1;
        }
        if left < 3 {
            out.extend(std::iter::repeat_n((length, 0), left));
            continue;
        }
        // A repeat straight after another of its kind multiplies it: the
        // count is digits of two or three bits, the first the most
        // significant, and each but the last one more than it says.
        let (symbol, digit) = if length == 0 { (17, 3) } else { (16, 2) };
        let mut rest = left - 3;
        let from = out.len();
        loop {
            out.push((symbol, (rest & ((1 << digit) - 1)) as u8));
            rest >>= digit;
            if rest == 0 {
                break;
            }
            rest -= 1;
        }
        out[from..].reverse();
    }
    out
}

// ---- blocks -----------------------------------------------------------------

/// One category's symbols cut into blocks, each of a type (§6).
pub(super) struct Split {
    /// Each block's type and its symbols, the first block's type 0.
    pub(super) blocks: Vec<(usize, u32)>,
    pub(super) types: usize,
}

impl Split {
    /// All `len` symbols in one block.
    fn whole(len: usize) -> Split {
        Split {
            blocks: vec![(0, len as u32)],
            types: 1,
        }
    }

    /// `symbols`, numbered in `alphabet`, cut where they change enough to pay
    /// for a code of their own.
    ///
    /// Pieces of [`PIECE`] symbols are merged with their neighbours while
    /// that saves, leaving runs, and the runs are clustered into types.
    pub(super) fn new(alphabet: &Alphabet, symbols: &[u16]) -> Split {
        /// About what a block costs to start: its type, its count's code, and
        /// that code's extra bits.
        const SWITCH: i64 = 16 * BIT as i64;
        if symbols.len() < 2 * PIECE {
            return Split::whole(symbols.len());
        }
        let mut runs: Vec<(Histogram, u32)> = symbols
            .chunks(PIECE)
            .map(|piece| {
                let mut counts = vec![0; alphabet.symbols.len()];
                for &symbol in piece {
                    counts[usize::from(symbol)] += 1;
                }
                (alphabet.histogram(counts), piece.len() as u32)
            })
            .collect();
        let mut savings: Vec<i64> = runs
            .windows(2)
            .map(|pair| alphabet.saving(&pair[0].0, &pair[1].0))
            .collect();
        while let Some((at, &saved)) =
            savings
                .iter()
                .enumerate()
                .reduce(|a, b| if b.1 > a.1 { b } else { a })
        {
            if saved + SWITCH <= 0 && runs.len() <= 2 * MAX_TYPES {
                break;
            }
            let (absorbed, len) = runs.remove(at + 1);
            runs[at].0.absorb(&absorbed, saved);
            runs[at].1 += len;
            savings.remove(at);
            if at < savings.len() {
                savings[at] = alphabet.saving(&runs[at].0, &runs[at + 1].0);
            }
            if at > 0 {
                savings[at - 1] = alphabet.saving(&runs[at - 1].0, &runs[at].0);
            }
        }
        let (histograms, lengths): (Vec<_>, Vec<_>) = runs.into_iter().unzip();
        let (types, clusters) = cluster(alphabet, histograms, MAX_TYPES);
        let mut blocks: Vec<(usize, u32)> = Vec::new();
        for (kind, len) in types.into_iter().zip(lengths) {
            match blocks.last_mut() {
                Some((last, sum)) if *last == kind => *sum += len,
                _ => blocks.push((kind, len)),
            }
        }
        Split {
            blocks,
            types: clusters.len(),
        }
    }
}

/// A walk over a split's symbols: the type of the block each one is in.
pub(super) struct Blocks<'a> {
    rest: std::slice::Iter<'a, (usize, u32)>,
    pub(super) kind: usize,
    left: u32,
}

impl<'a> Blocks<'a> {
    pub(super) fn new(split: &'a Split) -> Blocks<'a> {
        let mut rest = split.blocks.iter();
        let &(kind, left) = rest.next().unwrap_or(&(0, 0));
        Blocks { rest, kind, left }
    }

    /// Takes one symbol, and gives the block it starts, its type and its
    /// symbols, where it starts one after the first.
    pub(super) fn step(&mut self) -> Option<(usize, u32)> {
        let mut started = None;
        if self.left == 0 {
            if let Some(&(kind, len)) = self.rest.next() {
                (self.kind, self.left) = (kind, len);
                started = Some((kind, len));
            }
        }
        self.left = self.left.saturating_sub(1);
        started
    }
}

/// §6's memory of block types: the current one, and the one before it.
struct BlockTypes {
    types: usize,
    current: usize,
    previous: usize,
}

impl BlockTypes {
    fn new(types: usize) -> BlockTypes {
        BlockTypes {
            types,
            current: 0,
            previous: 1,
        }
    }

    /// The block type code of a switch to `kind`.
    fn code(&mut self, kind: usize) -> usize {
        let code = if kind == self.previous {
            0
        } else if kind == (self.current + 1) % self.types {
            1
        } else {
            kind + 2
        };
        self.previous = self.current;
        self.current = kind;
        code
    }
}

/// The code of a block of `len` symbols, and its extra bits.
fn block_count(len: u32) -> (usize, (u32, u32)) {
    let code = BLOCK_COUNTS.partition_point(|&(_, first)| first <= len.max(1)) - 1;
    let (extra, first) = BLOCK_COUNTS[code];
    (code, (len.max(1) - first, extra))
}

/// A category's blocks as they are written (§6).
struct Switches<'a> {
    blocks: Blocks<'a>,
    types: BlockTypes,
    /// The codes for block types and block counts, where there is more than
    /// one type.
    codes: Option<(Prefix, Prefix)>,
}

impl<'a> Switches<'a> {
    /// Sends a category's block types and its first block (§9.2).
    fn write(split: &'a Split, to: &mut Sink) -> Switches<'a> {
        write_count(split.types, to);
        let codes = (split.types > 1).then(|| {
            let mut kinds = vec![0; split.types + 2];
            let mut counts = [0; BLOCK_COUNTS.len()];
            let mut types = BlockTypes::new(split.types);
            for (at, &(kind, len)) in split.blocks.iter().enumerate() {
                if at > 0 {
                    kinds[types.code(kind)] += 1;
                }
                counts[block_count(len).0] += 1;
            }
            let codes = (Prefix::write(&kinds, to), Prefix::write(&counts, to));
            put_block_count(&codes.1, split.blocks[0].1, to);
            codes
        });
        Switches {
            blocks: Blocks::new(split),
            types: BlockTypes::new(split.types),
            codes,
        }
    }

    /// Takes one symbol, sending the block it starts where it starts one, and
    /// gives its block's type.
    fn step(&mut self, to: &mut Sink) -> usize {
        if let (Some((kind, len)), Some((kinds, counts))) = (self.blocks.step(), &self.codes) {
            kinds.put(self.types.code(kind), to);
            put_block_count(counts, len, to);
        }
        self.blocks.kind
    }
}

fn put_block_count(code: &Prefix, len: u32, to: &mut Sink) {
    let (symbol, (value, count)) = block_count(len);
    code.put(symbol, to);
    to.put(value, count);
}

/// §9.2's code for a count of block types or prefix codes, 1 to 256.
pub(super) fn write_count(count: usize, to: &mut Sink) {
    let Some(past) = (count as u32).checked_sub(1).filter(|&past| past > 0) else {
        to.put(0, 1);
        return;
    };
    let extra = past.ilog2();
    to.put(1 | extra << 1, 4);
    to.put(past - (1 << extra), extra);
}

// ---- contexts ---------------------------------------------------------------

/// A category's codes by context (§7): the code of each context of each block
/// type, and how often each code writes each symbol of the alphabet.
pub(super) struct Contexts {
    pub(super) map: Vec<usize>,
    pub(super) trees: Vec<Vec<u32>>,
}

impl Contexts {
    /// The codes that cost `histograms`, `contexts` a block type, least with
    /// the map that says which each one takes: each type's contexts are
    /// clustered and then what they leave, unless one code a type costs less.
    pub(super) fn cheapest(
        alphabet: &Alphabet,
        histograms: &[Histogram],
        contexts: usize,
    ) -> Contexts {
        let log = alphabet.log;
        let whole: Vec<Histogram> = histograms
            .chunks(contexts)
            .map(|of| alphabet.histogram(sum(of.iter().map(|histogram| &histogram.counts))))
            .collect();
        let each = MAX_TREES / whole.len();
        let mut found = Vec::new();
        let mut map = Vec::with_capacity(histograms.len());
        for of in histograms.chunks(contexts) {
            let (places, clusters) = cluster(alphabet, of.to_vec(), each);
            map.extend(places.into_iter().map(|place| found.len() + place));
            found.extend(clusters);
        }
        let (places, apart) = cluster(alphabet, found, MAX_TREES);
        // Where nothing is written there is nothing to tell apart.
        if apart.len() < 2 {
            return Contexts::whole(alphabet, &whole, contexts);
        }
        for tree in &mut map {
            *tree = places[*tree];
        }
        let price = |trees: &[Histogram], map: &[usize]| {
            let codes: u64 = trees.iter().map(|tree| tree.price).sum();
            codes + ContextMap::cheapest(log, map, trees.len()).map_or(0, |form| form.price)
        };
        let plain = by_type(whole.len(), contexts);
        if price(&whole, &plain) <= price(&apart, &map) {
            return Contexts::whole(alphabet, &whole, contexts);
        }
        Contexts {
            map,
            trees: apart.iter().map(|tree| alphabet.counts(tree)).collect(),
        }
    }

    /// A code for each block type of the histogram it is given.
    fn whole(alphabet: &Alphabet, types: &[Histogram], contexts: usize) -> Contexts {
        Contexts {
            map: by_type(types.len(), contexts),
            trees: types.iter().map(|tree| alphabet.counts(tree)).collect(),
        }
    }

    /// Sends NTREES and the context map (§7.3).
    fn write(&self, log: Log, to: &mut Sink) {
        write_count(self.trees.len(), to);
        if let Some(form) = ContextMap::cheapest(log, &self.map, self.trees.len()) {
            form.write(to);
        }
    }
}

/// The context map of a code for each of `types` block types.
fn by_type(types: usize, contexts: usize) -> Vec<usize> {
    (0..types)
        .flat_map(|kind| std::iter::repeat_n(kind, contexts))
        .collect()
}

/// Sends the code of each of `trees`.
fn write_codes(trees: &[Vec<u32>], to: &mut Sink) -> Vec<Prefix> {
    trees
        .iter()
        .map(|counts| Prefix::write(counts, to))
        .collect()
}

/// A context map as it is sent (§7.3): each code's number, moved to front or
/// as it is, with runs of zeros in symbols of their own.
pub(super) struct ContextMap {
    moved: bool,
    /// RLEMAX.
    longest: u32,
    /// Each symbol, and its extra bits.
    symbols: Vec<(usize, (u32, u32))>,
    counts: Vec<u32>,
    price: u64,
}

impl ContextMap {
    /// The form of `map`, which names `trees` codes, that costs least; one
    /// code needs no map.
    pub(super) fn cheapest(log: Log, map: &[usize], trees: usize) -> Option<ContextMap> {
        if trees < 2 {
            return None;
        }
        let moved = moved_to_front(map);
        // 64 contexts of 32 types are a run of zeros of at most eleven bits.
        [(true, &moved[..]), (false, map)]
            .into_iter()
            .flat_map(|(moved, values)| {
                (0..=11).map(move |longest| ContextMap::form(log, values, trees, moved, longest))
            })
            .min_by_key(|form| form.price)
    }

    fn form(log: Log, values: &[usize], trees: usize, moved: bool, longest: u32) -> ContextMap {
        let mut symbols = Vec::new();
        let mut at = 0;
        while at < values.len() {
            if values[at] > 0 {
                symbols.push((values[at] + longest as usize, (0, 0)));
                at += 1;
                continue;
            }
            // Symbol `k` stands for `2^k` to `2^(k + 1) - 1` zeros.
            let zeros = values[at..].iter().take_while(|&&value| value == 0);
            let zeros = zeros.count() as u32;
            let k = zeros.ilog2().min(longest);
            let run = zeros.min((2 << k) - 1);
            symbols.push((k as usize, (run - (1 << k), k)));
            at += run as usize;
        }
        let mut counts = vec![0; trees + longest as usize];
        let mut extra = if longest > 0 { 6 } else { 2 };
        for &(symbol, (_, bits)) in &symbols {
            counts[symbol] += 1;
            extra += u64::from(bits);
        }
        ContextMap {
            moved,
            longest,
            price: log.alone(&counts) + extra * BIT,
            symbols,
            counts,
        }
    }

    pub(super) fn write(&self, to: &mut Sink) {
        match self.longest.checked_sub(1) {
            None => to.put(0, 1),
            Some(past) => to.put(1 | past << 1, 5),
        }
        let code = Prefix::write(&self.counts, to);
        for &(symbol, (value, count)) in &self.symbols {
            code.put(symbol, to);
            to.put(value, count);
        }
        to.put(u32::from(self.moved), 1);
    }
}

/// §7.3's move-to-front transform: each value as its place in a list of the
/// values, the last one used first.
fn moved_to_front(values: &[usize]) -> Vec<usize> {
    let mut list: Vec<usize> = (0..MAX_TREES).collect();
    values
        .iter()
        .map(|&value| {
            let place = list.iter().position(|&held| held == value).unwrap_or(0);
            list[..=place].rotate_right(1);
            place
        })
        .collect()
}

// ---- the plan ---------------------------------------------------------------

/// What a meta-block is written in (§9.2): each category's blocks, and the
/// codes of their contexts.
pub(super) struct Plan {
    literal_blocks: Split,
    command_blocks: Split,
    distance_blocks: Split,
    pub(super) distances: Distances,
    /// Each literal block type's context mode.
    pub(super) modes: Vec<ContextMode>,
    pub(super) literal: Contexts,
    pub(super) command: Contexts,
    pub(super) distance: Contexts,
}

impl Plan {
    /// The plan of `commands`, whose first byte is the input's at `start`:
    /// one block type and one code a category, or where a meta-block `adapts`
    /// whatever costs least.
    pub(super) fn new(
        log: Log,
        input: &[u8],
        start: usize,
        commands: &[Command],
        adapts: bool,
    ) -> Plan {
        // Each category's symbols, in order; a literal also as where it
        // stands, which its context is read from.
        let mut literals: Vec<usize> = Vec::new();
        let mut symbols: Vec<u16> = Vec::with_capacity(commands.len());
        let mut sent: Vec<(Copied, usize)> = Vec::new();
        let mut at = start;
        for command in commands {
            let lowered = command.lowered();
            symbols.push(lowered.symbol as u16);
            sent.extend(lowered.distance);
            literals.extend(at..at + command.insert as usize);
            at += command.len();
        }
        let distances = if adapts {
            Distances::cheapest(log, &sent)
        } else {
            Distances::PLAIN
        };
        let far: Vec<u16> = sent
            .iter()
            .map(|(copied, _)| distances.symbol(copied).0 as u16)
            .collect();
        let bytes: Vec<u16> = literals.iter().map(|&at| u16::from(input[at])).collect();
        let literal = Category::new(log, &bytes, 256, adapts);
        let command = Category::new(log, &symbols, COMMANDS, adapts);
        let distance = Category::new(log, &far, distances.alphabet(), adapts);
        let mut modes = vec![ContextMode::Lsb6; literal.blocks.types];
        if !adapts {
            return Plan {
                modes,
                literal: literal.whole(LITERAL_CONTEXTS),
                command: command.whole(1),
                distance: distance.whole(DISTANCE_CONTEXTS),
                literal_blocks: literal.blocks,
                command_blocks: command.blocks,
                distance_blocks: distance.blocks,
                distances,
            };
        }

        // The mode whose contexts tell a type's bytes apart best, by what the
        // bytes cost with every context's code free.
        let in_mode = |modes: &[ContextMode]| {
            literal.histograms(LITERAL_CONTEXTS, |kind, at| {
                modes[kind].context_at(input, literals[at])
            })
        };
        let mut least = vec![u64::MAX; modes.len()];
        for mode in ContextMode::ALL {
            let histograms = in_mode(&vec![mode; modes.len()]);
            for (kind, contexts) in histograms.chunks(LITERAL_CONTEXTS).enumerate() {
                let price = contexts.iter().map(|of| log.entropy(&of.counts)).sum();
                if price < least[kind] {
                    (least[kind], modes[kind]) = (price, mode);
                }
            }
        }
        let by_byte = in_mode(&modes);
        let by_length = distance.histograms(DISTANCE_CONTEXTS, |_, at| sent[at].1);
        Plan {
            modes,
            literal: Contexts::cheapest(&literal.alphabet, &by_byte, LITERAL_CONTEXTS),
            command: command.whole(1),
            distance: Contexts::cheapest(&distance.alphabet, &by_length, DISTANCE_CONTEXTS),
            literal_blocks: literal.blocks,
            command_blocks: command.blocks,
            distance_blocks: distance.blocks,
            distances,
        }
    }

    /// The blocks of the literals, from the first.
    pub(super) fn literal_blocks(&self) -> Blocks<'_> {
        Blocks::new(&self.literal_blocks)
    }

    /// Writes the meta-block after its length: the rest of §9.2's header, and
    /// `commands`, whose first byte is the input's at `at`.
    pub(super) fn write(
        &self,
        log: Log,
        input: &[u8],
        mut at: usize,
        commands: &[Command],
        to: &mut Sink,
    ) {
        let mut literal_blocks = Switches::write(&self.literal_blocks, to);
        let mut command_blocks = Switches::write(&self.command_blocks, to);
        let mut distance_blocks = Switches::write(&self.distance_blocks, to);
        to.put(self.distances.postfix, 2);
        to.put(self.distances.direct >> self.distances.postfix, 4);
        for &mode in &self.modes {
            to.put(mode as u32, 2);
        }
        self.literal.write(log, to);
        self.distance.write(log, to);
        let literal_codes = write_codes(&self.literal.trees, to);
        let command_codes = write_codes(&self.command.trees, to);
        let distance_codes = write_codes(&self.distance.trees, to);

        for command in commands {
            let lowered = command.lowered();
            command_codes[command_blocks.step(to)].put(lowered.symbol, to);
            for (value, count) in lowered.extra {
                to.put(value, count);
            }
            for at in at..at + command.insert as usize {
                let kind = literal_blocks.step(to);
                let context = self.modes[kind].context_at(input, at);
                let tree = self.literal.map[kind * LITERAL_CONTEXTS + context];
                literal_codes[tree].put(usize::from(input[at]), to);
            }
            if let Some((copied, context)) = lowered.distance {
                let kind = distance_blocks.step(to);
                let tree = self.distance.map[kind * DISTANCE_CONTEXTS + context];
                let (symbol, (value, count)) = self.distances.symbol(&copied);
                distance_codes[tree].put(symbol, to);
                to.put(value, count);
            }
            at += command.len();
        }
    }
}

/// One category of a meta-block's symbols: literals, insert-and-copy lengths
/// or distances.
struct Category {
    alphabet: Alphabet,
    /// Each symbol, in order, by its number in the alphabet.
    symbols: Vec<u16>,
    blocks: Split,
}

impl Category {
    /// `symbols` of an alphabet of `size`, cut into blocks where they adapt.
    fn new(log: Log, symbols: &[u16], size: usize, adapts: bool) -> Category {
        let (alphabet, symbols) = Alphabet::new(log, symbols, size);
        let blocks = if adapts {
            Split::new(&alphabet, &symbols)
        } else {
            Split::whole(symbols.len())
        };
        Category {
            alphabet,
            symbols,
            blocks,
        }
    }

    /// The symbols of each of `contexts` in each block type: `context` gives a
    /// symbol's, by its block's type and its place.
    fn histograms(
        &self,
        contexts: usize,
        context: impl Fn(usize, usize) -> usize,
    ) -> Vec<Histogram> {
        let width = self.alphabet.symbols.len();
        let mut counts = vec![vec![0; width]; self.blocks.types * contexts];
        let mut blocks = Blocks::new(&self.blocks);
        for (at, &symbol) in self.symbols.iter().enumerate() {
            blocks.step();
            let slot = blocks.kind * contexts + context(blocks.kind, at);
            counts[slot][usize::from(symbol)] += 1;
        }
        counts
            .into_iter()
            .map(|counts| self.alphabet.histogram(counts))
            .collect()
    }

    /// One code a block type, whatever the context.
    fn whole(&self, contexts: usize) -> Contexts {
        Contexts::whole(&self.alphabet, &self.histograms(1, |_, _| 0), contexts)
    }
}
