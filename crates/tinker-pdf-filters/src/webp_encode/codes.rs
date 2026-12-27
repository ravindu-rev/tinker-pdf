//! Prefix codes (§3.7): the symbols an image's pixels are sent as, what they
//! cost, and the codes that send them.

use std::ops::Range;

use crate::deflate::{canonical, code_lengths, Code, Sink};
use crate::prices::{Log, BIT};
use crate::webp::vp8l::CODE_LENGTH_ORDER;

/// The green alphabet's values, and the prefix codes of copy lengths after
/// them (§3.7.2.3); the colour cache's places come after those.
const VALUES: usize = 256;
const LENGTH_CODES: usize = 24;
/// The prefix codes of distances.
const DISTANCE_CODES: usize = 40;
/// The longest prefix code word (§3.7.2.1.2: a length is 0 to 15), and the
/// longest of the code that sends the lengths, whose own are sent in three
/// bits.
const MAX_CODE_BITS: usize = 15;
const MAX_LENGTH_BITS: usize = 7;

/// §3.6.2.2's prefix code of a copy length or a distance code, both from one
/// up: the code, how many extra bits come after it, and their value.
pub(super) fn prefix(value: u32) -> (usize, u32, u32) {
    let past = value - 1;
    if past < 4 {
        return (past as usize, 0, 0);
    }
    let bits = past.ilog2() - 1;
    let code = 2 * bits + 2 + ((past >> bits) & 1);
    (code as usize, bits, past & ((1 << bits) - 1))
}

/// How many extra bits come after a prefix code.
fn extra_bits(code: usize) -> u32 {
    (code as u32).saturating_sub(2) >> 1
}

/// One thing sent for the pixel or the pixels at a place (§3.6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Token {
    /// A pixel, its four channels each in its own code.
    Literal(u32),
    /// A pixel the colour cache holds, by its place there.
    Cached(u32),
    /// A copy of `length` pixels from where §3.6.2.2.1's code `distance` says.
    Copy { length: u32, distance: u32 },
}

/// The five alphabets of a group (§3.7.2), end to end in one range of symbols:
/// green, with the copy lengths and the colour cache after it; red; blue;
/// alpha; and the distances. The counts of a group's symbols, their prices and
/// their code words are each one list in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Alphabets {
    /// The symbols of green's.
    green: usize,
}

impl Alphabets {
    /// Those of an image with a colour cache of `cache_bits`, none being no
    /// cache.
    pub(super) fn new(cache_bits: u32) -> Alphabets {
        let cache = if cache_bits == 0 { 0 } else { 1 << cache_bits };
        Alphabets {
            green: VALUES + LENGTH_CODES + cache,
        }
    }

    /// The symbols of all five.
    pub(super) fn len(self) -> usize {
        self.distances() + DISTANCE_CODES
    }

    /// Where the distances' symbols begin.
    fn distances(self) -> usize {
        self.green + 3 * VALUES
    }

    /// Each alphabet's symbols, in the order the codes are sent.
    pub(super) fn ranges(self) -> [Range<usize>; 5] {
        let red = self.green;
        [
            0..red,
            red..red + VALUES,
            red + VALUES..red + 2 * VALUES,
            red + 2 * VALUES..red + 3 * VALUES,
            self.distances()..self.len(),
        ]
    }

    /// A literal's four symbols, in the order they are sent.
    #[inline]
    fn literal(self, argb: u32) -> [usize; 4] {
        let [alpha, red, green, blue] = argb.to_be_bytes().map(usize::from);
        [
            green,
            self.green + red,
            self.green + VALUES + blue,
            self.green + 2 * VALUES + alpha,
        ]
    }

    /// The symbol of a place in the colour cache.
    #[inline]
    fn cached(place: u32) -> usize {
        VALUES + LENGTH_CODES + place as usize
    }

    /// Visits `token`'s symbols in the order they are sent, each with the extra
    /// bits after it: how many, and their value.
    #[inline]
    pub(super) fn visit(self, token: Token, mut each: impl FnMut(usize, u32, u32)) {
        match token {
            Token::Literal(argb) => {
                for symbol in self.literal(argb) {
                    each(symbol, 0, 0);
                }
            }
            Token::Cached(place) => each(Self::cached(place), 0, 0),
            Token::Copy { length, distance } => {
                let (code, bits, extra) = prefix(length);
                each(VALUES + code, bits, extra);
                let (code, bits, extra) = prefix(distance);
                each(self.distances() + code, bits, extra);
            }
        }
    }

    /// The extra bits that all the copies `counts` counts send.
    fn extra(self, counts: &[u32]) -> u64 {
        let of = |from: usize, codes: usize| -> u64 {
            let counts = counts[from..from + codes].iter().enumerate();
            counts
                .map(|(code, &count)| u64::from(count) * u64::from(extra_bits(code)))
                .sum()
        };
        of(VALUES, LENGTH_CODES) + of(self.distances(), DISTANCE_CODES)
    }
}

// ---- prices -----------------------------------------------------------------

/// What each symbol of a group costs, in [`BIT`]ths, in codes that suit some
/// counts of them.
pub(super) struct Prices {
    alphabets: Alphabets,
    /// Each symbol's code word.
    pub(super) symbols: Vec<u32>,
    /// A copy length's prefix code and a distance's, each with its extra bits.
    lengths: [u32; LENGTH_CODES],
    distances: [u32; DISTANCE_CODES],
}

impl Prices {
    /// The prices of codes for `counts`.
    ///
    /// A code word is a bit at least, but where a code has one symbol, which
    /// takes none (§3.7.2.1). A symbol a code does not have costs a little more
    /// than the rarest it could have had.
    pub(super) fn new(log: Log, alphabets: Alphabets, counts: &[u32]) -> Prices {
        let mut symbols = vec![0u32; alphabets.len()];
        for range in alphabets.ranges() {
            let counts = &counts[range.clone()];
            let whole = log.of(counts.iter().sum());
            let alone = counts.iter().filter(|&&count| count > 0).count() == 1;
            let mut bits = words(log, counts);
            for (price, &count) in symbols[range].iter_mut().zip(counts) {
                *price = match count {
                    0 => whole + 2 * BIT,
                    _ if alone => 0,
                    count => bits.next(count),
                } as u32;
            }
        }
        Prices::of(alphabets, symbols)
    }

    /// The prices of an image of which nothing is known but its pixels: a
    /// channel's values what they would cost were every pixel a literal, and
    /// what sends a copy about what it does in a picture that has some.
    pub(super) fn guess(log: Log, pixels: &[u32]) -> Prices {
        let alphabets = Alphabets::new(0);
        let mut counts = vec![0u32; alphabets.len()];
        for &argb in pixels {
            for symbol in alphabets.literal(argb) {
                counts[symbol] += 1;
            }
        }
        let mut symbols = Prices::new(log, alphabets, &counts).symbols;
        symbols[VALUES..VALUES + LENGTH_CODES].fill(5 * BIT as u32);
        symbols[alphabets.distances()..].fill(4 * BIT as u32);
        Prices::of(alphabets, symbols)
    }

    fn of(alphabets: Alphabets, symbols: Vec<u32>) -> Prices {
        let with_extra =
            |from: usize, code: usize| symbols[from + code] + extra_bits(code) * BIT as u32;
        Prices {
            lengths: core::array::from_fn(|code| with_extra(VALUES, code)),
            distances: core::array::from_fn(|code| with_extra(alphabets.distances(), code)),
            alphabets,
            symbols,
        }
    }

    /// What a pixel costs, `cached` being its place in the colour cache where
    /// it has one.
    #[inline]
    pub(super) fn pixel(&self, argb: u32, cached: Option<u32>) -> u64 {
        let of = |symbol: usize| u64::from(self.symbols[symbol]);
        match cached {
            Some(place) => of(Alphabets::cached(place)),
            None => self.alphabets.literal(argb).into_iter().map(of).sum(),
        }
    }

    /// What copies of a length whose prefix code is `code` cost, but for their
    /// distance.
    #[inline]
    pub(super) fn length(&self, code: usize) -> u64 {
        u64::from(self.lengths[code])
    }

    /// What a distance costs, by §3.6.2.2.1's code for it.
    #[inline]
    pub(super) fn distance(&self, code: u32) -> u64 {
        u64::from(self.distances[prefix(code).0])
    }
}

/// About what the symbols of one group cost, as often as `counts` counts them,
/// with the extra bits after them and the five codes they are sent in.
pub(super) fn group_price(log: Log, alphabets: Alphabets, counts: &[u32]) -> u64 {
    let ranges = alphabets.ranges().into_iter();
    let codes: u64 = ranges.map(|range| code_price(log, &counts[range])).sum();
    codes + alphabets.extra(counts) * BIT
}

/// About what symbols sent `counts` times cost in a code of their own: the
/// code, sent as §3.7.2.1 sends it, and every symbol in it.
///
/// Worked from the counts' entropy, a code word being a bit at least, rather
/// than from the code [`Prefix`] makes, which costs a sort. The two differ by
/// little, and nothing but choices are made on this.
pub(super) fn code_price(log: Log, counts: &[u32]) -> u64 {
    let (mut total, mut used, mut last) = (0u32, 0u32, 0usize);
    for (symbol, &count) in counts.iter().enumerate() {
        if count > 0 {
            total += count;
            used += 1;
            last = symbol;
        }
    }
    if used <= 2 && last < VALUES {
        // §3.7.2.1.1: three bits, the symbols, and a bit for each where there
        // are two.
        return match used {
            2 => (19 + u64::from(total)) * BIT,
            _ if last < 2 => 4 * BIT,
            _ => 11 * BIT,
        };
    }
    let mut words = words(log, counts);
    let mut price = 0;
    // The code's lengths, as the counts of the symbols that send them.
    let mut sent = [0u32; 19];
    let (mut before, mut repeats, mut zeros) = (8usize, 0u32, 0u32);
    for &count in &counts[..=last] {
        if count == 0 {
            zeros += 1;
            continue;
        }
        if zeros > 0 {
            price += send_zeros(&mut sent, zeros);
            (zeros, repeats) = (0, 0);
        }
        let bits = words.next(count);
        price += u64::from(count) * bits;
        let length = ((bits + BIT / 2) / BIT).min(15) as usize;
        repeats = if length == before { repeats + 1 } else { 0 };
        before = length;
        sent[length] += 1;
        if repeats == 6 {
            // Six more of a length are sent as one repeat of it.
            sent[length] -= 6;
            sent[16] += 1;
            price += 2 * BIT;
            repeats = 0;
        }
    }
    // The code that sends them states about a dozen lengths in three bits each,
    // and a few bits say how many.
    price + log.entropy(&sent) + 42 * BIT
}

/// How long the words of a code are, one symbol that is sent after another.
///
/// Where they are few their code's own, which are whole bits: a symbol that is
/// hardly ever sent costs two that always are half a bit each. Where they are
/// many, the counts' entropy, a word being a bit at least, which saves a sort
/// and is nearly what the code comes to.
struct Words {
    log: Log,
    whole: u64,
    lengths: std::vec::IntoIter<u8>,
}

fn words(log: Log, counts: &[u32]) -> Words {
    /// The most symbols a code is made for.
    const FEW: usize = 32;
    let sent: Vec<u32> = counts.iter().copied().filter(|&count| count > 0).collect();
    let lengths = match sent.len() {
        2..=FEW => code_lengths(&sent, MAX_CODE_BITS),
        _ => Vec::new(),
    };
    Words {
        log,
        whole: log.of(sent.iter().sum()),
        lengths: lengths.into_iter(),
    }
}

impl Words {
    /// The bits of the next symbol's word, which is sent `count` times.
    fn next(&mut self, count: u32) -> u64 {
        match self.lengths.next() {
            Some(length) => u64::from(length) * BIT,
            None => (self.whole - self.log.of(count)).max(BIT),
        }
    }
}

/// Counts in `sent` what sends a run of `zeros` lengths of nought, and gives
/// what the extra bits after it cost.
fn send_zeros(sent: &mut [u32; 19], zeros: u32) -> u64 {
    let (mut long, mut left) = (zeros / 138, zeros % 138);
    if left >= 11 {
        (long, left) = (long + 1, 0);
    }
    sent[18] += long;
    let extra = u64::from(long) * 7;
    if left >= 3 {
        sent[17] += 1;
        return (extra + 3) * BIT;
    }
    sent[0] += left;
    extra * BIT
}

// ---- codes ------------------------------------------------------------------

/// A group's five codes (§3.7.2).
pub(super) struct Codes {
    alphabets: Alphabets,
    /// Each symbol's word, in [`Alphabets`]' order: the only symbol of a code
    /// of one takes no bits (§3.7.2.1).
    words: Vec<Code>,
}

impl Codes {
    /// Codes for `counts`, sent: each the one its symbols cost least in, or one
    /// of `evened` others that take less to send.
    pub(super) fn write(
        log: Log,
        alphabets: Alphabets,
        counts: &[u32],
        evened: usize,
        to: &mut Sink,
    ) -> Codes {
        let mut words = Vec::with_capacity(alphabets.len());
        for range in alphabets.ranges() {
            words.extend(write_code(log, &counts[range], evened, to));
        }
        Codes { alphabets, words }
    }

    /// Sends `token`.
    #[inline]
    pub(super) fn put(&self, token: Token, to: &mut Sink) {
        self.alphabets.visit(token, |symbol, bits, extra| {
            to.code(self.words[symbol]);
            to.put(extra, bits);
        });
    }
}

/// Sends a code for `counts` and gives its words: the code they cost least in,
/// or, of `evened` others that take less to send for being nearly as good, one
/// that costs less together with what sends it.
pub(super) fn write_code(log: Log, counts: &[u32], evened: usize, to: &mut Sink) -> Vec<Code> {
    let mut words = vec![(0, 0); counts.len()];
    let mut used = counts.iter().enumerate();
    let mut next = || {
        used.find(|&(_, &count)| count > 0)
            .map(|(symbol, _)| symbol)
    };
    // §3.7.2.1.1: a code nothing is sent in is one of the single symbol nought.
    let first = next().unwrap_or(0);
    let second = next();
    if next().is_none() && second.unwrap_or(first) < VALUES {
        write_simple(first as u32, second.map(|second| second as u32), to);
        if let Some(second) = second {
            // Two words of a bit, the lower symbol's the lower.
            (words[first], words[second]) = ((0, 1), (1, 1));
        }
        return words;
    }
    to.put(0, 1);
    let Some(_) = second else {
        // One symbol past 255, whose length is one though its word is none.
        let mut lengths = vec![0u8; counts.len()];
        lengths[first] = 1;
        Lengths::new(&lengths).write(to);
        return words;
    };
    let of = |weights: &[u32]| {
        let lengths = code_lengths(weights, MAX_CODE_BITS);
        let sent = Lengths::new(&lengths);
        let words = counts.iter().zip(&lengths);
        let words = words.map(|(&count, &length)| u64::from(count) * u64::from(length));
        (sent.bits() + words.sum::<u64>(), lengths, sent)
    };
    let mut best = of(counts);
    for &worth in WORTHS.iter().take(evened) {
        let other = of(&even(log, counts, worth));
        if other.0 < best.0 {
            best = other;
        }
    }
    let (_, lengths, sent) = best;
    sent.write(to);
    canonical(&lengths, &mut words);
    words
}

/// §3.7.2.1.1: a code of one symbol or of two, each below 256, the lower first.
fn write_simple(first: u32, second: Option<u32>, to: &mut Sink) {
    to.put(1, 1);
    to.put(u32::from(second.is_some()), 1);
    let wide = first > 1;
    to.put(u32::from(wide), 1);
    to.put(first, if wide { 8 } else { 1 });
    if let Some(second) = second {
        to.put(second, 8);
    }
}

/// What it is taken to be worth, in bits, that a symbol's word is as long as
/// the one's before it, from what helps most often on.
const WORTHS: [u64; 4] = [3, 6, 1, 12];

/// `counts` evened out: symbols beside one another that are sent about as often
/// each weighed as their mean, so that their words are of one length and a
/// repeat or two sends it. Two runs of them become one where that costs what is
/// sent in them less than `worth` bits.
fn even(log: Log, counts: &[u32], worth: u64) -> Vec<u32> {
    /// Symbols that weigh the same: how many, and what they count together.
    #[derive(Clone, Copy)]
    struct Run {
        symbols: u32,
        sum: u32,
    }
    /// What the weights are the counts' multiples of, for a mean to be told
    /// from the next.
    const SCALE: u64 = 16;
    // What a run costs, less what every symbol costs alike.
    let price = |run: Run| -> i64 {
        let mean = log.of(run.sum) as i64 - log.of(run.symbols) as i64;
        -(i64::from(run.sum) * mean)
    };
    let mut runs: Vec<Run> = Vec::new();
    for &count in counts {
        let mut run = Run {
            symbols: 1,
            sum: count,
        };
        while let Some(&last) = runs.last() {
            // Many symbols that are never sent stay so.
            let kept = (last.sum == 0) != (run.sum == 0) && (last.symbols > 3 || last.sum > 3);
            let both = Run {
                symbols: last.symbols + run.symbols,
                sum: last.sum + run.sum,
            };
            if kept || price(both) - price(last) - price(run) > (worth * BIT) as i64 {
                break;
            }
            run = both;
            runs.pop();
        }
        runs.push(run);
    }
    let mut weights = Vec::with_capacity(counts.len());
    for run in runs {
        let mean = SCALE * u64::from(run.sum) / u64::from(run.symbols);
        let weight = match run.sum {
            0 => 0,
            _ => mean.clamp(1, u64::from(u32::MAX)) as u32,
        };
        weights.extend(std::iter::repeat_n(weight, run.symbols as usize));
    }
    weights
}

/// A code's lengths as §3.7.2.1.2 sends them: run-length coded, in a code of
/// their own.
pub(super) struct Lengths {
    /// Each symbol of the code-length code, and its extra bits' value.
    sent: Vec<(u8, u8)>,
    /// Whether they stop at the last length that is not nought, and say so
    /// (`max_symbol`).
    stops: bool,
    /// The code-length code: its words' lengths, and the words.
    lengths: Vec<u8>,
    words: [Code; 19],
}

impl Lengths {
    /// `lengths`, all of them or up to the last that is not nought, whichever
    /// is shorter.
    ///
    /// `max_symbol` is taken for how many symbols of the code-length code are
    /// read, a repeat being one of them: `webp/vp8l.rs`'s decision.
    pub(super) fn new(lengths: &[u8]) -> Lengths {
        let last = lengths.iter().rposition(|&length| length > 0);
        let end = last.map_or(0, |last| last + 1);
        let whole = Lengths::of(length_symbols(lengths), false);
        let short = Lengths::of(length_symbols(&lengths[..end]), true);
        // There is no `max_symbol` below two.
        if short.sent.len() >= 2 && short.bits() < whole.bits() {
            short
        } else {
            whole
        }
    }

    fn of(sent: Vec<(u8, u8)>, stops: bool) -> Lengths {
        let mut counts = [0u32; 19];
        for &(symbol, _) in &sent {
            counts[usize::from(symbol)] += 1;
        }
        let mut words = [(0, 0); 19];
        let mut lengths = vec![0u8; 19];
        if counts.iter().filter(|&&count| count > 0).count() == 1 {
            // A code of one, whose symbol takes no bits.
            for (length, &count) in lengths.iter_mut().zip(&counts) {
                *length = u8::from(count > 0);
            }
        } else {
            lengths = code_lengths(&counts, MAX_LENGTH_BITS);
            canonical(&lengths, &mut words);
        }
        Lengths {
            sent,
            stops,
            lengths,
            words,
        }
    }

    /// How many of the code-length code's own lengths are sent: up to the last
    /// that is not nought in the order they go in, and four at least.
    fn count(&self) -> usize {
        let mut order = CODE_LENGTH_ORDER.iter();
        let last = order.rposition(|&symbol| self.lengths[symbol] > 0);
        last.map_or(4, |last| (last + 1).max(4))
    }

    /// `max_symbol` as it is sent: its value past two, and how many pairs of
    /// bits that takes past the first pair.
    fn limit(&self) -> (u32, u32) {
        let value = (self.sent.len() as u32).saturating_sub(2);
        let bits = u32::BITS - value.leading_zeros();
        (value, bits.div_ceil(2).max(1) - 1)
    }

    fn bits(&self) -> u64 {
        let of = |&(symbol, _): &(u8, u8)| {
            u64::from(self.words[usize::from(symbol)].1) + u64::from(repeat_bits(symbol))
        };
        let sent: u64 = self.sent.iter().map(of).sum();
        let limit = if self.stops {
            3 + 2 + 2 * u64::from(self.limit().1)
        } else {
            0
        };
        4 + 3 * self.count() as u64 + 1 + limit + sent
    }

    pub(super) fn write(&self, to: &mut Sink) {
        let count = self.count();
        to.put(count as u32 - 4, 4);
        for &symbol in &CODE_LENGTH_ORDER[..count] {
            to.put(u32::from(self.lengths[symbol]), 3);
        }
        to.put(u32::from(self.stops), 1);
        if self.stops {
            let (value, pairs) = self.limit();
            to.put(pairs, 3);
            to.put(value, 2 + 2 * pairs);
        }
        for &(symbol, extra) in &self.sent {
            to.code(self.words[usize::from(symbol)]);
            to.put(u32::from(extra), repeat_bits(symbol));
        }
    }
}

/// The extra bits after a symbol of the code-length code.
fn repeat_bits(symbol: u8) -> u32 {
    match symbol {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

/// `lengths` as §3.7.2.1.2's code-length symbols and the values of their extra
/// bits: 16 repeats the last length that was not nought three to six times, 17
/// a nought three to ten times, and 18 a nought eleven to 138 times.
pub(super) fn length_symbols(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    // What a 16 repeats before any length is read.
    let mut before = 8;
    let mut at = 0;
    while let Some(&length) = lengths.get(at) {
        let alike = lengths[at..].iter().take_while(|&&next| next == length);
        let mut left = alike.count();
        at += left;
        if length == 0 {
            while left >= 11 {
                let run = left.min(138);
                out.push((18, (run - 11) as u8));
                left -= run;
            }
            if left >= 3 {
                out.push((17, (left - 3) as u8));
                left = 0;
            }
        } else {
            if length != before {
                out.push((length, 0));
                before = length;
                left -= 1;
            }
            while left >= 3 {
                let run = left.min(6);
                out.push((16, (run - 3) as u8));
                left -= run;
            }
        }
        out.extend(std::iter::repeat_n((length, 0), left));
    }
    out
}
