//! Prefix codes that change over an image (§3.7.2.2): which of its tiles share
//! a group of five.

use super::codes::{code_price, group_price, Alphabets, Prices, Token};
use super::parse::{walk, Move};
use super::transforms::Raster;
use crate::prices::{Log, BIT};

/// A tile's side, as a power of two, at least here and at most in the format:
/// three bits say it, less two (§3.7.2.2.1).
const MIN_TILE_BITS: u32 = 4;
const MAX_TILE_BITS: u32 = 9;
/// What a tile has to cost more than with codes of its own that cost nothing to
/// send, for it to start a group: about what the shortest codes take.
const LOSS: u64 = 96 * BIT;

/// How hard an image's tiles are looked through for groups.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parting {
    /// The most tiles: they are the smallest there are no more of.
    pub(super) tiles: usize,
    /// The most groups that tiles are put in, before those are made one that
    /// cost less so.
    pub(super) groups: usize,
    /// How many times every tile goes to the group that suits it best, the
    /// groups then being what is in them.
    pub(super) rounds: usize,
}

/// An image and what is sent of it.
#[derive(Clone, Copy)]
pub(super) struct Sent<'a> {
    pub(super) raster: Raster<'a>,
    pub(super) moves: &'a [Move],
    pub(super) cache_bits: u32,
}

impl Sent<'_> {
    pub(super) fn alphabets(&self) -> Alphabets {
        Alphabets::new(self.cache_bits)
    }

    /// Visits each token, with the column and the row of its first pixel.
    pub(super) fn walk(&self, mut visit: impl FnMut(usize, usize, Token)) {
        let width = self.raster.width;
        let (mut x, mut y, mut before) = (0, 0, 0);
        walk(
            self.raster.pixels,
            self.moves,
            self.cache_bits,
            |at, token| {
                x += at - before;
                before = at;
                if x >= width {
                    (x, y) = (x % width, y + x / width);
                }
                visit(x, y, token);
            },
        );
    }
}

/// The group of each tile of an image, and how many there are.
pub(super) struct Groups {
    bits: u32,
    across: usize,
    of: Vec<u16>,
    pub(super) count: usize,
}

impl Groups {
    /// One group for all of an image.
    pub(super) fn one() -> Groups {
        Groups {
            bits: MAX_TILE_BITS,
            across: 0,
            of: Vec::new(),
            count: 1,
        }
    }

    /// The groups along a row of pixels.
    #[inline]
    pub(super) fn row(&self, y: usize) -> Row<'_> {
        let from = (y >> self.bits) * self.across;
        Row {
            bits: self.bits,
            of: self.of.get(from..from + self.across).unwrap_or(&[]),
        }
    }

    /// The entropy image (§3.7.2.2.1): the size of its tiles, its width, and
    /// its pixels, whose red and green are the group.
    pub(super) fn image(&self) -> (u32, usize, Vec<u32>) {
        let pixels = self.of.iter();
        let pixels = pixels.map(|&group| 0xff00_0000 | u32::from(group) << 8);
        (self.bits, self.across, pixels.collect())
    }

    /// How often each symbol is sent in each group.
    pub(super) fn counts(&self, sent: &Sent<'_>) -> Vec<Vec<u32>> {
        let alphabets = sent.alphabets();
        let mut counts = vec![vec![0u32; alphabets.len()]; self.count];
        sent.walk(|x, y, token| {
            let counts = &mut counts[self.row(y).of(x)];
            alphabets.visit(token, |symbol, _, _| counts[symbol] += 1);
        });
        counts
    }
}

/// The groups along a row of pixels.
#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    bits: u32,
    of: &'a [u16],
}

impl Row<'_> {
    /// The group of the pixel in column `x`.
    #[inline]
    pub(super) fn of(self, x: usize) -> usize {
        self.of.get(x >> self.bits).map_or(0, |&group| group.into())
    }
}

/// `sent`'s tiles put in groups, each to have codes of its own, where that
/// costs less than one group for all of them.
pub(super) fn part(log: Log, sent: &Sent<'_>, parting: &Parting) -> Groups {
    let (width, height) = (sent.raster.width, sent.raster.height());
    let tiles = |bits: u32| width.div_ceil(1 << bits) * height.div_ceil(1 << bits);
    let bits = (MIN_TILE_BITS..MAX_TILE_BITS)
        .find(|&bits| tiles(bits) <= parting.tiles)
        .unwrap_or(MAX_TILE_BITS);
    if parting.groups < 2 || tiles(bits) < 2 {
        return Groups::one();
    }
    let groups = Tiles::new(log, sent, bits).part(parting);
    let price = |groups: &Groups| -> u64 {
        let counts = groups.counts(sent);
        let of = counts.iter();
        of.map(|counts| group_price(log, sent.alphabets(), counts))
            .sum()
    };
    // The entropy image, by how many tiles there are of each group.
    let mut tiles = vec![0u32; groups.count];
    for &group in &groups.of {
        tiles[usize::from(group)] += 1;
    }
    if price(&groups) + code_price(log, &tiles) < price(&Groups::one()) {
        groups
    } else {
        Groups::one()
    }
}

/// The symbols of a tile, how often each is sent, and what they cost in codes of
/// their own that cost nothing to send.
struct Tile {
    symbols: Vec<(u16, u32)>,
    alone: u64,
}

impl Tile {
    fn new(log: Log, alphabets: Alphabets, counts: &[u32]) -> Tile {
        let ranges = alphabets.ranges().into_iter();
        let symbols = counts.iter().enumerate();
        let symbols = symbols.filter(|&(_, &count)| count > 0);
        Tile {
            alone: ranges.map(|range| log.entropy(&counts[range])).sum(),
            symbols: symbols.map(|(at, &count)| (at as u16, count)).collect(),
        }
    }

    fn price(&self, prices: &Prices) -> u64 {
        let of = |&(symbol, count): &(u16, u32)| {
            u64::from(count) * u64::from(prices.symbols[usize::from(symbol)])
        };
        self.symbols.iter().map(of).sum()
    }

    fn add(&self, counts: &mut [u32]) {
        for &(symbol, count) in &self.symbols {
            counts[usize::from(symbol)] += count;
        }
    }
}

/// An image's tiles.
struct Tiles {
    log: Log,
    alphabets: Alphabets,
    bits: u32,
    across: usize,
    tiles: Vec<Tile>,
}

impl Tiles {
    /// The tiles of `sent`, `1 << bits` pixels a side: a token is in the one its
    /// first pixel is in.
    fn new(log: Log, sent: &Sent<'_>, bits: u32) -> Tiles {
        let alphabets = sent.alphabets();
        let across = sent.raster.width.div_ceil(1 << bits);
        let down = sent.raster.height().div_ceil(1 << bits);
        // What a row of tiles counts, one row after another.
        let mut counts = vec![0u32; across * alphabets.len()];
        let mut tiles = Vec::with_capacity(across * down);
        let mut take = |counts: &mut Vec<u32>, rows: usize| {
            for _ in 0..rows {
                let of = counts.chunks(alphabets.len());
                tiles.extend(of.map(|counts| Tile::new(log, alphabets, counts)));
                counts.fill(0);
            }
        };
        let mut row = 0;
        sent.walk(|x, y, token| {
            take(&mut counts, (y >> bits) - row);
            row = y >> bits;
            let from = (x >> bits) * alphabets.len();
            alphabets.visit(token, |symbol, _, _| counts[from + symbol] += 1);
        });
        take(&mut counts, down - row);
        Tiles {
            log,
            alphabets,
            bits,
            across,
            tiles,
        }
    }

    /// Puts the tiles in groups: the one that the groups there are suit worst
    /// starts another, while there may be more; then each goes where it is
    /// suited best; and then groups are joined.
    fn part(&self, parting: &Parting) -> Groups {
        let mut place = vec![0usize; self.tiles.len()];
        let whole = self.prices(&self.held(&place, 1)[0]);
        let mut paid: Vec<u64> = self.tiles.iter().map(|tile| tile.price(&whole)).collect();
        let mut count = 1;
        while count < parting.groups {
            let lost = self.tiles.iter().zip(&paid);
            let lost = lost.map(|(tile, &paid)| paid.saturating_sub(tile.alone));
            let worst = lost
                .enumerate()
                .reduce(|a, b| if b.1 > a.1 { b } else { a });
            let Some((worst, _)) = worst.filter(|&(_, lost)| lost > LOSS) else {
                break;
            };
            let mut counts = vec![0u32; self.alphabets.len()];
            self.tiles[worst].add(&mut counts);
            let prices = self.prices(&counts);
            for ((tile, place), paid) in self.tiles.iter().zip(&mut place).zip(&mut paid) {
                let price = tile.price(&prices);
                if price < *paid {
                    (*place, *paid) = (count, price);
                }
            }
            count += 1;
        }
        for _ in 0..parting.rounds {
            self.settle(&self.held(&place, count), &mut place);
        }
        let mut groups = self.held(&place, count);
        self.join(&mut groups, &mut place);
        self.settle(&groups, &mut place);
        self.numbered(&place, count)
    }

    fn prices(&self, counts: &[u32]) -> Prices {
        Prices::new(self.log, self.alphabets, counts)
    }

    /// What each of `count` groups counts, `place` saying which each tile is in.
    fn held(&self, place: &[usize], count: usize) -> Vec<Vec<u32>> {
        let mut groups = vec![vec![0u32; self.alphabets.len()]; count];
        for (tile, &place) in self.tiles.iter().zip(place) {
            tile.add(&mut groups[place]);
        }
        groups
    }

    /// Puts each tile in the group that suits it best, of those that count
    /// anything.
    fn settle(&self, groups: &[Vec<u32>], place: &mut [usize]) {
        let used = groups
            .iter()
            .enumerate()
            .filter(|(_, counts)| counts_any(counts));
        let prices: Vec<(usize, Prices)> =
            used.map(|(at, counts)| (at, self.prices(counts))).collect();
        for (tile, place) in self.tiles.iter().zip(place) {
            let of = prices.iter().map(|(at, prices)| (tile.price(prices), *at));
            if let Some((_, best)) = of.min() {
                *place = best;
            }
        }
    }

    /// Makes one of two groups, the two that save most by it first, as long as
    /// two save anything.
    fn join(&self, groups: &mut [Vec<u32>], place: &mut [usize]) {
        let price = |counts: &[u32]| group_price(self.log, self.alphabets, counts) as i64;
        let together = |a: &[u32], b: &[u32]| {
            let counts: Vec<u32> = a.iter().zip(b).map(|(a, b)| a + b).collect();
            price(&counts)
        };
        let count = groups.len();
        let mut alone: Vec<Option<i64>> = groups
            .iter()
            .map(|counts| counts_any(counts).then(|| price(counts)))
            .collect();
        // What each pair saves, in the row of the earlier of the two.
        let pair = |a: usize, b: usize| a.min(b) * count + a.max(b);
        let saving = |groups: &[Vec<u32>], alone: &[Option<i64>], a: usize, b: usize| {
            Some(alone[a]? + alone[b]? - together(&groups[a], &groups[b]))
        };
        let mut saves: Vec<Option<i64>> = vec![None; count * count];
        for a in 0..count {
            for b in a + 1..count {
                saves[pair(a, b)] = saving(groups, &alone, a, b);
            }
        }
        while let Some((at, _)) = saves
            .iter()
            .enumerate()
            .filter_map(|(at, &saved)| Some((at, saved?)))
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
            .filter(|&(_, saved)| saved > 0)
        {
            let (a, b) = (at / count, at % count);
            let absorbed = core::mem::replace(&mut groups[b], vec![0; self.alphabets.len()]);
            for (count, more) in groups[a].iter_mut().zip(&absorbed) {
                *count += more;
            }
            (alone[a], alone[b]) = (Some(price(&groups[a])), None);
            for place in place.iter_mut().filter(|place| **place == b) {
                *place = a;
            }
            for other in (0..count).filter(|&other| other != a && other != b) {
                saves[pair(other, a)] = saving(groups, &alone, other, a);
                saves[pair(other, b)] = None;
            }
            saves[at] = None;
        }
    }

    /// The groups that `place` puts tiles in, numbered as they come.
    fn numbered(&self, place: &[usize], count: usize) -> Groups {
        let mut number = vec![None; count];
        let mut next = 0u16;
        let of = place.iter().map(|&place| {
            *number[place].get_or_insert_with(|| {
                next += 1;
                next - 1
            })
        });
        Groups {
            of: of.collect(),
            bits: self.bits,
            across: self.across,
            count: usize::from(next),
        }
    }
}

fn counts_any(counts: &[u32]) -> bool {
    counts.iter().any(|&count| count > 0)
}
