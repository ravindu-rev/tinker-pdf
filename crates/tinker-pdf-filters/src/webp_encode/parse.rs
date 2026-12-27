//! An image cut into tokens (§3.6.2): which of its pixels are sent as
//! themselves, which by their place in the colour cache, and which as a copy of
//! pixels before them.

use std::ops::Range;

use super::codes::{prefix, Alphabets, Prices, Token};
use super::groups::Groups;
use super::transforms::Raster;
use crate::webp::vp8l::{CACHE_MULTIPLIER, DISTANCE_MAP};

/// The longest copy (§3.6.2.2: "The maximum backward reference length is
/// limited to 4096").
pub(super) const MAX_LENGTH: usize = 4096;
/// §3.6.2.2.1's codes for the pixels close by.
const NEAR_CODES: usize = DISTANCE_MAP.len();
/// The farthest back a copy reaches, in pixels: what the last prefix code of a
/// distance holds, less the codes for the pixels close by, and one more, whose
/// code with the longest length would be [`LITERAL`].
pub(super) const WINDOW: usize = (1 << 20) - NEAR_CODES - 1;
/// The most bits a colour cache's size has (§3.6.2.3).
pub(super) const MAX_CACHE_BITS: u32 = 11;
/// A chain entry that names no position.
const EMPTY: u32 = u32::MAX;

// ---- the colour cache -------------------------------------------------------

/// The place of a colour in a cache of `bits`, of which there are some.
#[inline]
fn place(argb: u32, bits: u32) -> u32 {
    argb.wrapping_mul(CACHE_MULTIPLIER) >> (32 - bits)
}

/// The colour cache (§3.6.2.3). Every pixel goes into it, copied ones too, so
/// what it holds at a pixel is the same however those before were sent.
pub(super) struct Cache {
    colours: Vec<u32>,
    bits: u32,
}

impl Cache {
    /// A cache of `bits`, none being no cache.
    pub(super) fn new(bits: u32) -> Cache {
        Cache {
            colours: vec![0; if bits == 0 { 0 } else { 1 << bits }],
            bits,
        }
    }

    /// The place `argb` is held in, if it is; it goes in then.
    #[inline]
    pub(super) fn meet(&mut self, argb: u32) -> Option<u32> {
        if self.bits == 0 {
            return None;
        }
        let place = place(argb, self.bits);
        let last = core::mem::replace(&mut self.colours[place as usize], argb);
        (last == argb).then_some(place)
    }
}

/// Which pixels a cache holds when they come, a bit for each.
pub(super) struct Hits {
    words: Vec<u64>,
    cache_bits: u32,
}

impl Hits {
    pub(super) fn new(pixels: &[u32], cache_bits: u32) -> Hits {
        let mut cache = Cache::new(cache_bits);
        let pixels = if cache_bits == 0 { &[] } else { pixels };
        let words = pixels.chunks(64).map(|pixels| {
            let pixels = pixels.iter().enumerate();
            pixels.fold(0, |word, (bit, &argb)| {
                word | u64::from(cache.meet(argb).is_some()) << bit
            })
        });
        Hits {
            words: words.collect(),
            cache_bits,
        }
    }

    /// Where the cache holds the pixel `argb` that stands at `at`, if it does.
    #[inline]
    fn place(&self, at: usize, argb: u32) -> Option<u32> {
        let word = self.words.get(at / 64)?;
        (word >> (at % 64) & 1 == 1).then(|| place(argb, self.cache_bits))
    }
}

// ---- distances --------------------------------------------------------------

/// §3.6.2.2.1's mapping of an image, read backwards: the code of each distance.
pub(super) struct Distances {
    /// By distance, the lowest code that stands for it of those for the pixels
    /// close by, or nought where none does.
    near: Vec<u8>,
}

impl Distances {
    /// The mapping for an image `width` pixels wide.
    pub(super) fn new(width: usize) -> Distances {
        // The farthest is seven rows up and eight pixels to the left.
        let mut near = vec![0; 7 * width + 9];
        for (code, &offset) in DISTANCE_MAP.iter().enumerate().rev() {
            near[back(offset, width)] = code as u8 + 1;
        }
        Distances { near }
    }

    /// The code of a distance in pixels.
    #[inline]
    pub(super) fn code(&self, distance: usize) -> u32 {
        match self.near.get(distance) {
            Some(&code) if code > 0 => u32::from(code),
            _ => (distance + NEAR_CODES) as u32,
        }
    }
}

/// How far back in scan-line order an offset of the mapping reaches, which is a
/// pixel at least.
fn back((x, y): (i8, i8), width: usize) -> usize {
    let distance = i64::from(x) + i64::from(y) * width as i64;
    distance.max(1) as usize
}

/// The distances the first `most` codes stand for, each once, with the lowest
/// code for it.
fn nearest(width: usize, most: usize) -> Vec<(usize, u32)> {
    let mut nearest: Vec<(usize, u32)> = Vec::with_capacity(most);
    for (code, &offset) in (1..).zip(&DISTANCE_MAP).take(most) {
        let distance = back(offset, width);
        if nearest.iter().all(|&(known, _)| known != distance) {
            nearest.push((distance, code));
        }
    }
    nearest
}

// ---- moves ------------------------------------------------------------------

/// What is sent at a position: a pixel, or a copy, its length less one in
/// twelve bits and the code of its distance less one in the twenty above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move(u32);

/// A pixel, sent as itself or by its place in the cache.
pub(super) const LITERAL: Move = Move(u32::MAX);

impl Move {
    pub(super) fn copy(length: usize, code: u32) -> Move {
        Move((code - 1) << 12 | (length as u32 - 1))
    }

    /// A copy's length, and the code of its distance.
    pub(super) fn copied(self) -> Option<(u32, u32)> {
        (self != LITERAL).then_some(((self.0 & 0xfff) + 1, (self.0 >> 12) + 1))
    }
}

/// Visits what `moves` send of `pixels` with a colour cache of `cache_bits`:
/// each token, and where the first pixel it stands for is.
pub(super) fn walk(
    pixels: &[u32],
    moves: &[Move],
    cache_bits: u32,
    mut visit: impl FnMut(usize, Token),
) {
    let mut cache = Cache::new(cache_bits);
    let mut at = 0;
    while let (Some(&argb), Some(&here)) = (pixels.get(at), moves.get(at)) {
        let Some((length, distance)) = here.copied() else {
            let token = cache.meet(argb).map_or(Token::Literal(argb), Token::Cached);
            visit(at, token);
            at += 1;
            continue;
        };
        visit(at, Token::Copy { length, distance });
        let copied = &pixels[at..at + length as usize];
        if cache_bits > 0 {
            for &argb in copied {
                cache.meet(argb);
            }
        }
        at += copied.len();
    }
}

/// The bits of the colour cache that `moves` cost least with, none being among
/// the sizes: `price` is what the symbols of each size cost, as often as they
/// are counted.
pub(super) fn best_cache(
    pixels: &[u32],
    moves: &[Move],
    price: impl Fn(Alphabets, &[u32]) -> u64,
) -> u32 {
    // A cache of more places than there are pixels holds no more of them.
    let most = pixels.len().next_power_of_two().ilog2();
    let prices = (0..=MAX_CACHE_BITS.min(most)).map(|bits| {
        let alphabets = Alphabets::new(bits);
        let mut counts = vec![0; alphabets.len()];
        walk(pixels, moves, bits, |_, token| {
            alphabets.visit(token, |symbol, _, _| counts[symbol] += 1);
        });
        (price(alphabets, &counts), bits)
    });
    prices.min().map_or(0, |(_, bits)| bits)
}

// ---- the search -------------------------------------------------------------

/// How far a parse looks at each pixel, which bounds what it does there.
#[derive(Clone, Copy, Debug)]
pub(super) struct Search {
    /// How many of §3.6.2.2.1's codes for the pixels close by are tried.
    pub(super) near: usize,
    /// How many places farther off are tried, and how many runs of a colour are
    /// compared at all of them together.
    pub(super) chain: usize,
    pub(super) compared: usize,
    /// The length of a copy that ends the search.
    pub(super) enough: usize,
    /// How many of the lengths of one copy are priced: its own, and the longest
    /// of each prefix code below.
    pub(super) lengths: usize,
}

/// What an image's copies are found by.
pub(super) struct Finder<'a> {
    raster: Raster<'a>,
    search: Search,
    distances: Distances,
    near: Vec<(usize, u32)>,
    /// How many pixels from each on are of its colour, itself among them, up to
    /// the longest copy.
    runs: Vec<u16>,
    /// The last place before each pixel that has as many of its colour from it
    /// on and the same colour after them: a copy from there does not end where
    /// the colour does, as one from another place in a run would.
    before: Vec<u32>,
}

impl<'a> Finder<'a> {
    pub(super) fn new(raster: Raster<'a>, search: Search) -> Finder<'a> {
        let pixels = raster.pixels;
        let mut runs = vec![1u16; pixels.len()];
        for at in (1..pixels.len()).rev() {
            if pixels[at] == pixels[at - 1] {
                runs[at - 1] = (runs[at] + 1).min(MAX_LENGTH as u16);
            }
        }
        let bits = pixels.len().next_power_of_two().ilog2().clamp(8, 18);
        let mut last = vec![EMPTY; 1 << bits];
        let before = pixels.iter().zip(&runs).enumerate();
        let before = before.map(|(at, (&argb, &run))| {
            let after = pixels.get(at + usize::from(run)).copied();
            let slot = slot(argb, run, after.unwrap_or(0), bits);
            core::mem::replace(&mut last[slot], at as u32)
        });
        Finder {
            search,
            distances: Distances::new(raster.width),
            near: nearest(raster.width, search.near),
            before: before.collect(),
            runs,
            raster,
        }
    }

    /// The moves that cost least at `prices`, a set for each of `groups`, with a
    /// colour cache that holds the pixels `hits` says.
    ///
    /// A shortest path from the last pixel to the first: the pixels from a
    /// position on cost the least of what a move there does and those after it.
    /// A copy is of [`MAX_LENGTH`] pixels at most, so of the costs only as many
    /// are kept. From a distance close by, a copy at a pixel is a pixel longer
    /// than one at the next if this pixel is the same there too, so each one's
    /// length is known without a look at any other pixel; and so is that of the
    /// last copy found farther off, which is looked for again only where none
    /// is long.
    pub(super) fn cheapest(&self, prices: &[Prices], groups: &Groups, hits: &Hits) -> Vec<Move> {
        let Raster { pixels, width } = self.raster;
        let mut moves = vec![LITERAL; pixels.len()];
        let mut ahead = Ahead::new();
        let mut near = vec![0usize; self.near.len()];
        let (mut far, mut far_back) = (0usize, 0usize);
        for (y, row) in pixels.chunks_exact(width).enumerate().rev() {
            let groups = groups.row(y);
            for (x, &argb) in row.iter().enumerate().rev() {
                let at = y * width + x;
                let prices = &prices[groups.of(x)];
                let alone = prices.pixel(argb, hits.place(at, argb));
                let mut best = Best {
                    price: alone + ahead.from(at + 1),
                    chosen: LITERAL,
                };
                // One pixel more than a copy at the next pixel was of.
                let grown = |length: usize, back: usize| match at.checked_sub(back) {
                    Some(from) if pixels[from] == argb => (length + 1).min(MAX_LENGTH),
                    _ => 0,
                };
                // Copies up to this long are priced, from no farther off.
                let mut longest = 0;
                let mut offer = |lengths: Range<usize>, code: u32| {
                    let of = Offer {
                        at,
                        lengths,
                        code,
                        priced: self.search.lengths,
                    };
                    best.weigh(of, prices, &ahead);
                };
                for (length, &(back, code)) in near.iter_mut().zip(&self.near) {
                    *length = grown(*length, back);
                    if *length > longest {
                        offer(longest..*length, code);
                        longest = *length;
                    }
                }
                far = if far > 0 { grown(far, far_back) } else { 0 };
                if far > longest {
                    offer(longest..far, self.distances.code(far_back));
                    longest = far;
                }
                if longest < self.search.enough {
                    self.chain(at, longest, |lengths, back| {
                        (far, far_back) = (lengths.end, back);
                        offer(lengths, self.distances.code(back));
                    });
                }
                ahead.set(at, best.price);
                moves[at] = best.chosen;
            }
        }
        moves
    }

    /// Visits the copies at `at` of more than `longest` pixels among the places
    /// tried, nearest first and each longer than the last: from the last's
    /// length to its own, and how far back it is.
    pub(super) fn chain(
        &self,
        at: usize,
        mut longest: usize,
        mut visit: impl FnMut(Range<usize>, usize),
    ) {
        let pixels = self.raster.pixels;
        let most = (pixels.len() - at).min(MAX_LENGTH);
        let mut compared = self.search.compared;
        let mut from = self.before[at];
        for _ in 0..self.search.chain {
            let place = from as usize;
            let within = from != EMPTY && at - place <= WINDOW;
            if !within || longest >= most || compared == 0 {
                return;
            }
            if pixels[place + longest] == pixels[at + longest] {
                let length = self.common(at, place, most, &mut compared);
                if length > longest {
                    visit(longest..length, at - place);
                    longest = length;
                    if length >= self.search.enough {
                        return;
                    }
                }
            }
            from = self.before[place];
        }
    }

    /// How many pixels, up to `most`, are the same from `at` on and from `from`
    /// on, as far as comparing `left` more runs of a colour says.
    pub(super) fn common(&self, at: usize, from: usize, most: usize, left: &mut usize) -> usize {
        let pixels = self.raster.pixels;
        let mut length = 0;
        while length < most && *left > 0 {
            *left -= 1;
            if pixels[at + length] != pixels[from + length] {
                break;
            }
            let (here, there) = (self.runs[at + length], self.runs[from + length]);
            length += usize::from(here.min(there));
            if here != there {
                // One goes on in the colour where the other has changed.
                break;
            }
        }
        length.min(most)
    }
}

/// The slot of a colour, how much of a run of it is left, and what comes after.
fn slot(argb: u32, run: u16, after: u32, bits: u32) -> usize {
    let word = u64::from(argb) << 32 | u64::from(after ^ u32::from(run) << 7);
    (word.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - bits)) as usize
}

/// What the pixels from each of the next [`MAX_LENGTH`] positions on cost.
struct Ahead(Vec<u64>);

impl Ahead {
    /// A power of two more than the longest copy.
    const KEPT: usize = 2 * MAX_LENGTH;

    /// At the end of the image, where nothing is left to send.
    fn new() -> Ahead {
        Ahead(vec![0; Self::KEPT])
    }

    #[inline]
    fn from(&self, at: usize) -> u64 {
        self.0[at % Self::KEPT]
    }

    #[inline]
    fn set(&mut self, at: usize, price: u64) {
        self.0[at % Self::KEPT] = price;
    }
}

/// Copies at a position, of any length in a range but its first and from one
/// distance, whose code is `code`; and how many of the lengths are priced.
struct Offer {
    at: usize,
    lengths: Range<usize>,
    code: u32,
    priced: usize,
}

/// The cheapest move found at a position, and what the pixels from there on
/// cost with it.
struct Best {
    price: u64,
    chosen: Move,
}

impl Best {
    /// Prices the copies of an offer: of the lengths one prefix code stands for
    /// only the longest, which costs what they all do and leaves the least to
    /// send.
    #[inline]
    fn weigh(&mut self, offer: Offer, prices: &Prices, ahead: &Ahead) {
        let distance = prices.distance(offer.code);
        let mut length = offer.lengths.end;
        for _ in 0..offer.priced {
            let (code, _, extra) = prefix(length as u32);
            let price = distance + prices.length(code) + ahead.from(offer.at + length);
            if price < self.price {
                self.price = price;
                self.chosen = Move::copy(length, offer.code);
            }
            // The longest of the prefix code before.
            length -= extra as usize + 1;
            if length <= offer.lengths.start {
                return;
            }
        }
    }
}
