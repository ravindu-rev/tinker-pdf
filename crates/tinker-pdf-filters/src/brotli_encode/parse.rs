//! The input cut into commands: where its bytes stand already, in the output
//! or in the static dictionary, and which of those copies to take.

use std::ops::Range;
use std::sync::LazyLock;

use crate::brotli::{
    COPY_LENGTHS, DICTIONARY, DOFFSET, INSERT_LENGTHS, MAX_DICT_WORD, MIN_DICT_WORD, NDBITS,
    TRANSFORMS,
};
use crate::deflate::common;
use crate::prices::{Log, BIT};

use super::plan::{sum, Plan, LITERAL_CONTEXTS};
use super::{command_symbol, implied, length_code, Command, Copied, Distances, Params, Ring};

/// A chain entry that names no position. No offset reaches it.
const EMPTY: u32 = u32::MAX;
/// How far back the densest parse looks for a copy of two or three bytes,
/// which pays only where its distance is cheap.
const NEAR: usize = 64;
/// The places the densest parse keeps for a command to start from, how many
/// of them try the copies no short code stands for, and how far behind the
/// cheapest one may be and still be tried.
const STARTS: usize = 4;
const FULL_STARTS: usize = 2;
const SLACK: i64 = 12 * BIT as i64;

// ---- the output -------------------------------------------------------------

/// Where each four bytes of the window last stood: the newest position in
/// each hash's bucket, and the position before each one in its bucket, both
/// as offsets from a base.
pub(super) struct Chains {
    head: Vec<u32>,
    /// By offset, modulo a power of two no smaller than the window or the
    /// input.
    before: Vec<u32>,
    /// The bits of a hash.
    bits: u32,
    base: usize,
}

impl Chains {
    pub(super) fn new(len: usize, window_bits: u32) -> Chains {
        let slots = len.next_power_of_two().min(1 << window_bits);
        let bits = slots.ilog2().clamp(8, 17);
        Chains {
            head: vec![EMPTY; 1 << bits],
            before: vec![EMPTY; slots],
            bits,
            base: 0,
        }
    }

    /// Forgets every position, and counts from `base`.
    pub(super) fn restart(&mut self, base: usize) {
        self.base = base;
        self.head.fill(EMPTY);
    }

    /// Enters each position of `range` that four bytes follow.
    pub(super) fn enter(&mut self, input: &[u8], range: Range<usize>) {
        let mask = self.before.len() - 1;
        for at in range {
            let Some(bucket) = bucket(&input[at..], self.bits) else {
                return;
            };
            let offset = at - self.base;
            self.before[offset & mask] = self.head[bucket];
            self.head[bucket] = offset as u32;
        }
    }

    /// The position before `at` in its bucket. Where `at` is so far back that
    /// a later position has its slot, the answer is that one's, or none if it
    /// is not before `at`: a candidate like any other, held to its bytes.
    fn previous(&self, at: usize) -> Option<usize> {
        let offset = at - self.base;
        let before = self.before[offset & (self.before.len() - 1)];
        (before != EMPTY && (before as usize) < offset).then(|| self.base + before as usize)
    }
}

/// The bucket, of `2^bits`, of the first four of `bytes`.
fn bucket(bytes: &[u8], bits: u32) -> Option<usize> {
    let word = u32::from_le_bytes(*bytes.first_chunk::<4>()?);
    Some((word.wrapping_mul(0x9E37_79B1) >> (u32::BITS - bits)) as usize)
}

// ---- the static dictionary --------------------------------------------------

/// A transform's suffix, and its number.
type Suffix = (&'static [u8], u32);

/// The transforms that put one prefix before a word, by what they make of the
/// word (§8).
#[derive(Default)]
struct Affixes {
    /// The word as it is, with its first letter a capital, and all capitals.
    cased: [Vec<Suffix>; 3],
    /// The word less its last 1 to 9 bytes.
    cut: [Vec<Suffix>; 9],
}

/// The static dictionary, found by what its words begin with.
pub(super) struct Words {
    /// Where each bucket's entries start, and where the last one's end.
    first: Vec<u32>,
    /// Each word's length and its number among those of its length.
    entries: Vec<(u8, u16)>,
    prefixes: Vec<(&'static [u8], Affixes)>,
}

/// The bits of a word's bucket.
const WORD_BITS: u32 = 14;

/// The lengths the dictionary has words of, each with the bits that number
/// its words.
pub(super) fn word_lengths() -> impl Iterator<Item = (usize, u8)> {
    (MIN_DICT_WORD..=MAX_DICT_WORD).zip(NDBITS.into_iter().skip(MIN_DICT_WORD))
}

static WORDS: LazyLock<Words> = LazyLock::new(|| {
    let mut words: Vec<(usize, u8, u16)> = Vec::new();
    for (length, bits) in word_lengths() {
        for number in 0..1u16 << bits {
            let bucket = bucket(word(length, number), WORD_BITS);
            words.extend(bucket.map(|bucket| (bucket, length as u8, number)));
        }
    }
    words.sort_unstable();
    let mut first = vec![0u32; (1 << WORD_BITS) + 1];
    for &(bucket, ..) in &words {
        first[bucket + 1] += 1;
    }
    for at in 1..first.len() {
        first[at] += first[at - 1];
    }

    let mut prefixes: Vec<(&'static [u8], Affixes)> = Vec::new();
    for (number, &(prefix, elementary, suffix)) in TRANSFORMS.iter().enumerate() {
        let at = prefixes.iter().position(|&(known, _)| known == prefix);
        let at = at.unwrap_or_else(|| {
            prefixes.push((prefix, Affixes::default()));
            prefixes.len() - 1
        });
        let affixes = &mut prefixes[at].1;
        // A word less its first bytes, 3 to 11, does not begin as its bucket
        // does, and is not looked for.
        let group = match usize::from(elementary) {
            of @ 0..=2 => &mut affixes.cased[of],
            of @ 12..=20 => &mut affixes.cut[of - 12],
            _ => continue,
        };
        group.push((suffix, number as u32));
    }
    Words {
        first,
        entries: words
            .into_iter()
            .map(|(_, length, number)| (length, number))
            .collect(),
        prefixes,
    }
});

/// Word `number` of those of `length` bytes.
fn word(length: usize, number: u16) -> &'static [u8] {
    let from = DOFFSET[length] as usize + usize::from(number) * length;
    DICTIONARY.get(from..from + length).unwrap_or_default()
}

impl Words {
    pub(super) fn table() -> &'static Words {
        &WORDS
    }

    /// Leaves in `found` the words, transformed, that `ahead` starts with:
    /// each longer than the last, and none farther than a longer one. `reach`
    /// is how far a copy may go back into the output, past which distances
    /// number the words.
    pub(super) fn find(&self, ahead: &[u8], reach: u32, found: &mut Vec<Copied>) {
        found.clear();
        for (prefix, affixes) in &self.prefixes {
            if begins(ahead, prefix) {
                let rest = &ahead[prefix.len()..];
                self.find_cased(prefix.len(), rest, affixes, reach, found);
            }
        }
        found.sort_unstable_by_key(|copied| core::cmp::Reverse((copied.bytes, !copied.distance)));
        let mut nearest = u32::MAX;
        found.retain(|copied| {
            let nearer = copied.distance < nearest;
            nearest = nearest.min(copied.distance);
            nearer
        });
        found.reverse();
    }

    /// The words, past a prefix of `prefix` bytes, that `ahead` starts with.
    fn find_cased(
        &self,
        prefix: usize,
        ahead: &[u8],
        affixes: &Affixes,
        reach: u32,
        found: &mut Vec<Copied>,
    ) {
        let Some(&start) = ahead.first_chunk::<4>() else {
            return;
        };
        for (case, suffixes) in affixes.cased.iter().enumerate() {
            // What a word made capitals starts with in the dictionary, if it
            // is one of all but the few that have a capital there already.
            let mut small = start;
            match case {
                0 => {}
                1 if start[0].is_ascii_uppercase() => small[0].make_ascii_lowercase(),
                2 if !start.iter().any(u8::is_ascii_lowercase) => small.make_ascii_lowercase(),
                _ => continue,
            }
            let cut = if case == 0 { &affixes.cut[..] } else { &[] };
            if suffixes.is_empty() && cut.is_empty() {
                continue;
            }
            let Some(bucket) = bucket(&small, WORD_BITS) else {
                continue;
            };
            let entries = self.first[bucket] as usize..self.first[bucket + 1] as usize;
            for &(length, number) in &self.entries[entries] {
                let word = word(usize::from(length), number);
                let cuts = word.len() - same_cased(word, ahead, case);
                // A byte more than the word and `ahead` differ in may be cut,
                // and be the one the suffix begins with. What is left must be
                // as much as the bucket was found by.
                let most = cut.len().min(word.len() - MIN_DICT_WORD);
                for cut_off in cuts..=(cuts + 1).min(most) {
                    let kept = word.len() - cut_off;
                    let suffixes = match cut_off.checked_sub(1) {
                        None => suffixes,
                        Some(at) => &cut[at],
                    };
                    for &(suffix, transform) in suffixes {
                        if begins(&ahead[kept..], suffix) {
                            let id = (transform << NDBITS[word.len()]) + u32::from(number);
                            found.push(Copied {
                                length: u32::from(length),
                                bytes: (prefix + kept + suffix.len()) as u32,
                                distance: reach + 1 + id,
                                code: None,
                                dictionary: true,
                            });
                        }
                    }
                }
            }
        }
    }
}

/// Whether `bytes` begin with `affix`, asked of its first byte first: that is
/// what most of them differ in.
fn begins(bytes: &[u8], affix: &[u8]) -> bool {
    affix.is_empty() || (bytes.first() == affix.first() && bytes.starts_with(affix))
}

/// How many bytes `ahead` shares with `word` as transform `case` writes it:
/// as it is, its first letter a capital, or all capitals.
fn same_cased(word: &[u8], ahead: &[u8], case: usize) -> usize {
    word.iter()
        .zip(ahead)
        .enumerate()
        .take_while(|&(at, (&held, &byte))| {
            if case == 0 || (case == 1 && at > 0) {
                return byte == held;
            }
            // §8 makes capitals of `a` to `z` alone below 192, and of the
            // characters above, which take more than a byte, in its own way.
            held < 192 && byte == held.to_ascii_uppercase()
        })
        .count()
}

// ---- the parse --------------------------------------------------------------

/// What a meta-block's commands are found with.
pub(super) struct Parser<'a> {
    pub(super) input: &'a [u8],
    /// The meta-block.
    pub(super) range: Range<usize>,
    pub(super) params: Params,
    /// The farthest a copy reaches back.
    pub(super) window: usize,
    /// Every position of the input up to the meta-block's end.
    pub(super) chains: &'a Chains,
    pub(super) log: Log,
}

impl Parser<'_> {
    /// How far back a copy at `at` may go.
    fn reach(&self, at: usize) -> usize {
        self.window.min(at)
    }

    /// The bytes at `at`, up to the meta-block's end, that stand `distance`
    /// back too, if they are more than `least`.
    fn longer(&self, at: usize, distance: usize, least: usize) -> Option<usize> {
        let (from, end) = (at - distance, self.range.end);
        if at + least >= end || self.input[at + least] != self.input[from + least] {
            return None;
        }
        let bytes = common(&self.input[at..end], &self.input[from..from + end - at]);
        (bytes > least).then_some(bytes)
    }

    /// Visits the copies at `at` of more than `longest` bytes and more than
    /// three, nearest first and each longer than the last, among the level's
    /// count of candidates.
    fn walk(&self, at: usize, longest: usize, mut visit: impl FnMut(usize, u32)) {
        let mut longest = longest.max(3);
        if at + longest >= self.range.end {
            return;
        }
        let reach = self.reach(at);
        let mut next = self.chains.previous(at);
        for _ in 0..self.params.chain {
            let Some(there) = next.filter(|&there| at - there <= reach) else {
                return;
            };
            if let Some(bytes) = self.longer(at, at - there, longest) {
                longest = bytes;
                visit(bytes, (at - there) as u32);
                if bytes >= self.params.nice || at + bytes == self.range.end {
                    return;
                }
            }
            next = self.chains.previous(there);
        }
    }

    /// The meta-block in commands, each the copy that saves most where it is
    /// found, or the best of the few after it; `ring` is what its first
    /// command finds.
    pub(super) fn parse(&self, mut ring: Ring) -> Vec<Command> {
        let literal = self.literal();
        let words = self.params.adapts.then(Words::table);
        let mut scratch = Vec::new();
        let mut commands = Vec::new();
        let (mut from, mut at, end) = (self.range.start, self.range.start, self.range.end);
        while at < end {
            let Some((mut saved, mut copied)) = self.best(at, ring, literal, words, &mut scratch)
            else {
                at += 1;
                continue;
            };
            for _ in 0..self.params.delays {
                if copied.bytes as usize >= self.params.nice || at + 1 >= end {
                    break;
                }
                match self.best(at + 1, ring, literal, words, &mut scratch) {
                    Some((more, next)) if more > saved + BIT as i64 => {
                        (saved, copied) = (more, next);
                        at += 1;
                    }
                    _ => break,
                }
            }
            commands.push(Command {
                insert: (at - from) as u32,
                copy: Some(copied),
            });
            ring = ring.after(&copied);
            at += copied.bytes as usize;
            from = at;
        }
        if from < end {
            commands.push(Command {
                insert: (end - from) as u32,
                copy: None,
            });
        }
        commands
    }

    /// What a literal is taken to cost before there is a code: the bytes'
    /// entropy, less an eighth that contexts and the copies' choice of what
    /// to leave will save.
    fn literal(&self) -> i64 {
        let mut counts = [0u32; 256];
        for &byte in &self.input[self.range.clone()] {
            counts[usize::from(byte)] += 1;
        }
        let each = self.log.entropy(&counts) / self.range.len() as u64;
        (each - each / 8).max(BIT) as i64
    }

    /// The copy at `at` that saves most over literals of `literal` each, and
    /// what it saves, where any saves anything. Its price is what a command
    /// and its distance cost about, before there are codes.
    fn best(
        &self,
        at: usize,
        ring: Ring,
        literal: i64,
        words: Option<&Words>,
        scratch: &mut Vec<Copied>,
    ) -> Option<(i64, Copied)> {
        const ONE: i64 = BIT as i64;
        let reach = self.reach(at);
        let mut best: Option<(i64, Copied)> = None;
        let mut offer = |copied: Copied| {
            let distance = match copied.code {
                Some(0) => 0,
                Some(1..=3) => 3 * ONE,
                Some(_) => 5 * ONE,
                None => self.log.of(copied.distance) as i64 + 3 * ONE,
            };
            let saved = i64::from(copied.bytes) * literal - 6 * ONE - distance;
            if saved > best.map_or(0, |(most, _)| most) {
                best = Some((saved, copied));
            }
        };
        let mut longest = 1;
        for code in 0..self.params.short_codes {
            let Some(distance) = ring.distance(code).filter(|&d| d as usize <= reach) else {
                continue;
            };
            if let Some(bytes) = self.longer(at, distance as usize, longest) {
                longest = bytes;
                offer(Copied::back(bytes, distance, Some(code as u8)));
            }
        }
        if longest < self.params.nice {
            self.walk(at, longest, |bytes, distance| {
                longest = bytes;
                offer(Copied::back(bytes, distance, ring.code(distance)));
            });
        }
        // No word saves what a copy longer than any of them does.
        if let Some(words) = words.filter(|_| longest < 2 * MAX_DICT_WORD) {
            words.find(&self.input[at..self.range.end], reach as u32, scratch);
            scratch.iter().copied().for_each(&mut offer);
        }
        best
    }

    /// Every position's copies: from the output, nearest first and each
    /// longer than the last, and then from the dictionary.
    pub(super) fn copies(&self) -> Copies {
        let mut copies = Copies {
            first: Vec::with_capacity(self.range.len() + 1),
            all: Vec::new(),
        };
        let mut words = Vec::new();
        let mut long: Option<(usize, u32)> = None;
        for at in self.range.clone() {
            copies.first.push(copies.all.len() as u32);
            // Inside a long copy the next position's is the same one, a byte
            // shorter, and is not looked for again.
            long = long
                .map(|(bytes, distance)| (bytes - 1, distance))
                .filter(|&(bytes, _)| bytes >= self.params.nice);
            if let Some((bytes, distance)) = long {
                copies.all.push(Copied::back(bytes, distance, None));
                continue;
            }
            let mut longest = 1;
            for distance in 1..=self.reach(at).min(NEAR) {
                match self.longer(at, distance, longest) {
                    Some(bytes @ 2..=3) => {
                        longest = bytes;
                        copies.all.push(Copied::back(bytes, distance as u32, None));
                    }
                    // The chain finds these.
                    Some(_) => break,
                    None => {}
                }
            }
            self.walk(at, 3, |bytes, distance| {
                copies.all.push(Copied::back(bytes, distance, None));
                long = Some((bytes, distance));
            });
            long = long.filter(|&(bytes, _)| bytes >= self.params.nice);
            if long.is_none() {
                let ahead = &self.input[at..self.range.end];
                Words::table().find(ahead, self.reach(at) as u32, &mut words);
                copies.all.extend_from_slice(&words);
            }
        }
        copies.first.push(copies.all.len() as u32);
        copies
    }

    /// The meta-block in the commands that cost least at `prices`, of those
    /// made of `copies` and `ring`'s distances.
    ///
    /// A shortest path over the positions a copy may end at. Wherever one
    /// ends the next command's literals may start, and every copy is tried
    /// from the few starts cheapest to be at: a literal costs the same
    /// whichever start it is counted from, so one that is behind stays behind
    /// but for what its lengths' codes and its last distances save it.
    pub(super) fn cheapest(&self, ring: Ring, prices: &Prices, copies: &Copies) -> Vec<Command> {
        let len = self.range.len();
        // The copy length codes of all but the long copies, which are few.
        let codes: Vec<u8> = (0..self.params.nice as u32)
            .map(|length| length_code(&COPY_LENGTHS, length.max(2)).0 as u8)
            .collect();
        let mut nodes = vec![Node::UNREACHED; len + 1];
        nodes[0] = Node {
            price: 0,
            ring,
            ..Node::UNREACHED
        };
        // The cheapest first.
        let mut starts: Vec<Start> = Vec::with_capacity(STARTS + 1);
        let mut at = 0;
        while at < len {
            if nodes[at].price != u64::MAX {
                settle(&mut nodes, at);
                let key = nodes[at].price as i64 - prices.literals[at] as i64;
                let place = starts.partition_point(|start| start.key <= key);
                if place < STARTS {
                    let ring = nodes[at].ring;
                    let start = Start {
                        key,
                        at,
                        near: core::array::from_fn(|code| ring.distance(code).unwrap_or(u32::MAX)),
                    };
                    starts.insert(place, start);
                    starts.truncate(STARTS);
                }
            }
            let mut longest = 0;
            let here = self.range.start + at;
            let reach = self.reach(here);
            for (rank, start) in starts.iter().enumerate() {
                if start.key > starts[0].key + SLACK {
                    break;
                }
                let price = start.price(prices, at);
                let insert = length_code(&INSERT_LENGTHS, (at - start.at) as u32).0;
                // The commands that end `least` bytes on and up to all of
                // `copied`, a long one taken as it stands.
                let mut offer = |copied: Copied, least: usize, distance: u64| {
                    let most = copied.bytes as usize;
                    let least = if most >= self.params.nice {
                        most
                    } else {
                        least
                    };
                    let lengths = match copied.code {
                        Some(0) => &prices.repeats[insert],
                        _ => &prices.sends[insert],
                    };
                    for bytes in least..=most {
                        let mut copied = copied;
                        if !copied.dictionary {
                            copied.length = bytes as u32;
                            copied.bytes = bytes as u32;
                        }
                        let copy = match codes.get(copied.length as usize) {
                            Some(&code) => usize::from(code),
                            None => length_code(&COPY_LENGTHS, copied.length).0,
                        };
                        let price = price + lengths[copy] + distance;
                        let node = &mut nodes[at + bytes];
                        if price < node.price {
                            node.price = price;
                            node.last = Some((start.at, copied));
                        }
                    }
                };
                let mut covered = 1;
                for (code, &distance) in start.near[..self.params.short_codes].iter().enumerate() {
                    if distance as usize > reach {
                        continue;
                    }
                    if let Some(bytes) = self.longer(here, distance as usize, covered) {
                        // What repeating the last distance costs is with the
                        // lengths.
                        let sent = if code == 0 { 0 } else { prices.distances[code] };
                        let copied = Copied::back(bytes, distance, Some(code as u8));
                        offer(copied, covered + 1, sent);
                        covered = bytes;
                    }
                }
                if rank < FULL_STARTS {
                    for &copied in copies.at(at) {
                        let bytes = copied.bytes as usize;
                        if copied.dictionary {
                            offer(copied, bytes, prices.distance(copied.distance));
                        } else if bytes > covered {
                            offer(copied, covered + 1, prices.distance(copied.distance));
                            covered = bytes;
                        }
                    }
                }
                longest = longest.max(covered);
            }
            at += if longest >= self.params.nice {
                longest
            } else {
                1
            };
        }

        // The last command: one whose copy ends the meta-block, or literals
        // to its end from the start they cost least from.
        let mut commands = Vec::new();
        settle(&mut nodes, len);
        let tail = starts
            .iter()
            .map(|start| {
                let price = start.price(prices, len) + prices.tail(len - start.at);
                (price, start.at)
            })
            .min();
        let mut end = len;
        if let Some((_, from)) = tail.filter(|&(price, _)| price < nodes[len].price) {
            commands.push(Command {
                insert: (len - from) as u32,
                copy: None,
            });
            end = from;
        }
        while let Some((from, copied)) = nodes[end].last {
            commands.push(Command {
                insert: (end - copied.bytes as usize - from) as u32,
                copy: Some(copied),
            });
            end = from;
        }
        commands.reverse();
        commands
    }
}

/// Every position's copies, end to end.
pub(super) struct Copies {
    /// Where each position's start, and where the last one's end.
    first: Vec<u32>,
    all: Vec<Copied>,
}

impl Copies {
    fn at(&self, at: usize) -> &[Copied] {
        &self.all[self.first[at] as usize..self.first[at + 1] as usize]
    }
}

/// A place for a command to start from.
struct Start {
    /// What it costs to be there, less the literals before it.
    key: i64,
    at: usize,
    /// The distance each short code stands for there, or one past any where
    /// it stands for none.
    near: [u32; 16],
}

impl Start {
    /// What literals from here to `at` cost, with everything before them.
    fn price(&self, prices: &Prices, at: usize) -> u64 {
        (self.key + prices.literals[at] as i64) as u64
    }
}

/// The cheapest way found for a command to end at a position.
#[derive(Clone, Copy)]
struct Node {
    price: u64,
    /// Where that command starts, and its copy.
    last: Option<(usize, Copied)>,
    /// The last distances after it, once the position is [`settle`]d.
    ring: Ring,
}

impl Node {
    const UNREACHED: Node = Node {
        price: u64::MAX,
        last: None,
        ring: Ring::START,
    };
}

/// Fixes how the command that ends at `at` sends its distance, by a short
/// code where one stands for it, and the last distances after it: what it
/// starts from is settled, and nothing before `at` will change it.
fn settle(nodes: &mut [Node], at: usize) {
    let Some((from, mut copied)) = nodes[at].last else {
        return;
    };
    let ring = nodes[from].ring;
    if copied.code.is_none() && !copied.dictionary {
        copied.code = ring.code(copied.distance);
    }
    nodes[at].last = Some((from, copied));
    nodes[at].ring = ring.after(&copied);
}

/// What each symbol costs under a plan's codes.
pub(super) struct Prices {
    /// The literals before each position of the meta-block, together.
    literals: Vec<u64>,
    /// A command by its insert and copy length codes, their extra bits with
    /// them: one that sends its distance, that apart; and one that repeats
    /// the last, implied or sent.
    sends: [[u64; 24]; 24],
    repeats: [[u64; 24]; 24],
    distances: Vec<u64>,
    alphabet: Distances,
}

impl Prices {
    /// The prices `plan` leaves, the plan of `commands` for `range`.
    pub(super) fn new(
        log: Log,
        input: &[u8],
        range: &Range<usize>,
        commands: &[Command],
        plan: &Plan,
    ) -> Prices {
        // A symbol its code does not have costs a little more than the
        // rarest it could have had.
        let symbols = |counts: &[u32]| -> Vec<u64> {
            let whole = log.of(counts.iter().sum());
            counts
                .iter()
                .map(|&count| match count {
                    0 => whole + 2 * BIT,
                    count => (whole - log.of(count)).max(BIT / 2),
                })
                .collect()
        };

        // A byte costs what the code of the block and context it stands in
        // says, one a copy wrote what a literal there would have.
        let trees: Vec<Vec<u64>> = plan
            .literal
            .trees
            .iter()
            .map(|counts| symbols(counts))
            .collect();
        let mut literals = Vec::with_capacity(range.len() + 1);
        let mut total = 0;
        literals.push(total);
        let mut blocks = plan.literal_blocks();
        let mut at = range.start;
        for command in commands {
            for ordinal in 0..command.len() {
                if ordinal < command.insert as usize {
                    blocks.step();
                }
                let context = plan.modes[blocks.kind].context_at(input, at);
                let tree = plan.literal.map[blocks.kind * LITERAL_CONTEXTS + context];
                total += trees[tree][usize::from(input[at])];
                literals.push(total);
                at += 1;
            }
        }

        let commands = symbols(&sum(plan.command.trees.iter()));
        let distances = symbols(&sum(plan.distance.trees.iter()));
        let mut sends = [[0; 24]; 24];
        let mut repeats = [[0; 24]; 24];
        for insert in 0..24 {
            for copy in 0..24 {
                let extra = u64::from(INSERT_LENGTHS[insert].0 + COPY_LENGTHS[copy].0) * BIT;
                sends[insert][copy] = commands[command_symbol(insert, copy, false)] + extra;
                repeats[insert][copy] = if implied(insert, copy) {
                    commands[command_symbol(insert, copy, true)] + extra
                } else {
                    sends[insert][copy] + distances[0]
                };
            }
        }
        Prices {
            literals,
            sends,
            repeats,
            distances,
            alphabet: plan.distances,
        }
    }

    /// A command of `insert` literals and no copy, the literals apart.
    fn tail(&self, insert: usize) -> u64 {
        let insert = length_code(&INSERT_LENGTHS, insert as u32).0;
        if implied(insert, 0) {
            self.repeats[insert][0]
        } else {
            self.sends[insert][0]
        }
    }

    /// A distance no short code stands for.
    fn distance(&self, distance: u32) -> u64 {
        let (symbol, (_, extra)) = self.alphabet.long(distance);
        self.distances[symbol] + u64::from(extra) * BIT
    }
}
