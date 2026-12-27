//! The lossless bitstream (§3): which transforms an image goes through, and
//! the image written behind them.

use super::codes::{group_price, Alphabets, Codes, Prices};
use super::groups::{part, Groups, Parting, Sent};
use super::parse::{best_cache, Finder, Hits, Move, Search};
use super::transforms::{
    chained, colours, decorrelate, differences, indexed, less_green, predict, Blocks, Predictors,
    Raster, Shares, Start,
};
use super::WebpEffort;
use crate::deflate::Sink;
use crate::prices::{Log, BIT};
use crate::webp::vp8l::bundled;

/// An effort's numbers. Each bounds what is done for a pixel, or for a tile or
/// a block of them, so an image takes time in proportion to its size whatever
/// it shows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    /// The pixels each plan is tried on, taken from all over an image that has
    /// more, and what they are parsed by.
    pub(super) tried: usize,
    trial: Search,
    /// How many of the plans that were cheapest are written whole, for the
    /// smallest of them.
    whole: usize,
    /// What the image is parsed by, and how many times: each time at the prices
    /// that the codes of the time before had.
    search: Search,
    passes: usize,
    parting: Parting,
    /// How many sizes of colour cache, from the best for one group of codes
    /// down, are weighed with the groups there are then, and none beside them.
    caches: u32,
    /// How many codes that take less to send are weighed against the best.
    evened: usize,
    predictors: Predictors,
    shares: Shares,
    /// Whether the plans are tried that are the best of hardly any image but one
    /// made by a formula.
    all: bool,
}

const ALL_MODES: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

impl WebpEffort {
    pub(super) const fn params(self) -> Params {
        const TRIAL: Search = Search {
            near: 4,
            chain: 2,
            compared: 32,
            enough: 32,
            lengths: 2,
        };
        match self {
            Self::Fast => Params {
                tried: 1 << 16,
                trial: TRIAL,
                whole: 1,
                search: Search {
                    near: 6,
                    chain: 4,
                    compared: 64,
                    enough: 32,
                    lengths: 2,
                },
                passes: 1,
                parting: Parting {
                    tiles: 256,
                    groups: 16,
                    rounds: 1,
                },
                caches: 1,
                evened: 1,
                predictors: Predictors {
                    bits: 3,
                    sizes: 2,
                    modes: &[1, 2, 7, 11, 12],
                    rounds: 1,
                },
                shares: Shares {
                    bits: 4,
                    sizes: 2,
                    every: 2,
                    rounds: 1,
                    step: 4,
                },
                all: false,
            },
            Self::Ratio => Params {
                tried: 1 << 17,
                trial: TRIAL,
                whole: 2,
                search: Search {
                    near: 16,
                    chain: 32,
                    compared: 256,
                    enough: 128,
                    lengths: 6,
                },
                passes: 2,
                parting: Parting {
                    tiles: 512,
                    groups: 24,
                    rounds: 1,
                },
                caches: 2,
                evened: 2,
                predictors: Predictors {
                    bits: 3,
                    sizes: 3,
                    modes: ALL_MODES,
                    rounds: 2,
                },
                shares: Shares {
                    bits: 3,
                    sizes: 4,
                    every: 1,
                    rounds: 1,
                    step: 1,
                },
                all: false,
            },
            Self::Dense => Params {
                tried: usize::MAX,
                trial: TRIAL,
                whole: 2,
                search: Search {
                    near: 48,
                    chain: 64,
                    compared: 1024,
                    enough: 512,
                    lengths: 24,
                },
                passes: 3,
                parting: Parting {
                    tiles: 2048,
                    groups: 32,
                    rounds: 3,
                },
                caches: 3,
                evened: 4,
                predictors: Predictors {
                    bits: 2,
                    sizes: 5,
                    modes: ALL_MODES,
                    rounds: 3,
                },
                shares: Shares {
                    bits: 3,
                    sizes: 4,
                    every: 1,
                    rounds: 2,
                    step: 1,
                },
                all: true,
            },
        }
    }
}

/// What the subresolution images (§3.6.1) are parsed by, whatever the effort:
/// they are small.
const SMALL: Search = Search {
    near: 16,
    chain: 16,
    compared: 128,
    enough: 128,
    lengths: 6,
};

/// §3.5, Table 1: the kinds of transform.
const PREDICTOR: u32 = 0;
const COLOUR: u32 = 1;
const SUBTRACT_GREEN: u32 = 2;
const COLOUR_INDEXING: u32 = 3;

/// Says that there is a transform, and of which kind.
fn begin(kind: u32, to: &mut Sink) {
    to.put(1, 1);
    to.put(kind, 2);
}

/// The transforms an image goes through, in the order they are done and sent:
/// a palette, predictors, and one of the two transforms that take from red and
/// blue what green says of them, which are of what the predictors leave: a
/// predictor's averages and clamps are of samples, and a difference that has
/// wrapped round is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) palette: bool,
    pub(super) predicted: Option<Start>,
    pub(super) colour: Colour,
}

/// What becomes of the green in red and in blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Colour {
    /// They keep it.
    Whole,
    /// Green is taken from both (§3.5.3).
    LessGreen,
    /// Shares of green are taken from both and of red from blue (§3.5.2).
    LessShares,
}

impl Plan {
    /// The plans worth trying for an image of `few` colours, where they are
    /// few enough for a palette. Those with the same predictors are beside one
    /// another.
    pub(super) fn all(few: Option<usize>, params: &Params) -> Vec<Plan> {
        let of = |palette, predicted, colour| Plan {
            palette,
            predicted,
            colour,
        };
        let mut plans = Vec::new();
        if let Some(few) = few {
            plans.push(of(true, None, Colour::Whole));
            if bundled(few) == 0 {
                plans.push(of(true, Some(Start::Entropy), Colour::Whole));
            }
        }
        plans.push(of(false, None, Colour::Whole));
        plans.push(of(false, None, Colour::LessGreen));
        plans.push(of(false, Some(Start::Entropy), Colour::LessGreen));
        plans.push(of(false, Some(Start::Entropy), Colour::LessShares));
        plans.push(of(false, Some(Start::Repeats), Colour::LessGreen));
        if params.all {
            plans.push(of(false, Some(Start::Repeats), Colour::Whole));
            plans.push(of(false, Some(Start::Entropy), Colour::Whole));
        }
        plans
    }
}

/// The bitstream of an image, header and all.
pub(super) fn stream(raster: Raster<'_>, effort: WebpEffort) -> Vec<u8> {
    let mut sink = Sink::default();
    // §3.4: the signature, the sides less one, whether any pixel is less than
    // opaque, and the version.
    sink.put(0x2f, 8);
    sink.put(raster.width as u32 - 1, 14);
    sink.put(raster.height() as u32 - 1, 14);
    let opaque = raster.pixels.iter().all(|&argb| argb >> 24 == 0xff);
    sink.put(u32::from(!opaque), 1);
    sink.put(0, 3);
    // What a faster effort finds may be the better for its different choices,
    // so a slower one looks at both.
    let efforts = WebpEffort::ALL
        .into_iter()
        .take_while(|&other| other <= effort);
    let images = efforts.map(|effort| Encoder::new(effort).image(raster));
    if let Some(image) = images.min_by_key(Sink::len) {
        sink.append(&image);
    }
    sink.align();
    sink.out
}

/// What a parse begins with: the prices of its first pass, and the size of the
/// colour cache.
pub(super) struct First {
    prices: Prices,
    cache_bits: u32,
}

/// An image some transforms have been done to: what they send, and what they
/// leave to send.
#[derive(Clone)]
pub(super) struct Stage {
    sent: Sink,
    pixels: Vec<u32>,
    width: usize,
}

impl Stage {
    fn raster(&self) -> Raster<'_> {
        Raster {
            pixels: &self.pixels,
            width: self.width,
        }
    }
}

/// An image's colours in one order (§3.5.4), and what sends them.
#[derive(Clone)]
pub(super) struct Palette {
    colours: Vec<u32>,
    sent: Sink,
}

impl Palette {
    /// `raster` as the places of its colours.
    fn stage(&self, raster: Raster<'_>) -> Stage {
        let (pixels, width) = indexed(raster, &self.colours);
        Stage {
            sent: self.sent.clone(),
            pixels,
            width,
        }
    }
}

/// An image's palette in the order it takes the least to send in, and in the
/// one that has like colours together, for predictors to go over.
pub(super) struct Palettes {
    cheapest: Palette,
    chained: Palette,
}

/// The last predictors fitted, and what they were fitted for, since plans that
/// differ in the colours alone share them.
pub(super) type Fitted = Option<((bool, Start, bool), Stage)>;

/// What writes an image at one effort.
pub(super) struct Encoder {
    log: Log,
    pub(super) params: Params,
}

impl Encoder {
    pub(super) fn new(effort: WebpEffort) -> Encoder {
        Encoder {
            log: Log::table(),
            params: effort.params(),
        }
    }

    /// An image behind the transforms that leave the least of it to send.
    fn image(&self, raster: Raster<'_>) -> Sink {
        let palettes = colours(raster.pixels).map(|colours| self.palettes(&colours));
        let palettes = palettes.as_ref();
        let part = self.part(raster);
        let part = part.as_ref().map_or(raster, |(pixels, width)| Raster {
            pixels,
            width: *width,
        });
        let mut fitted = None;
        let few = palettes.map(|palettes| palettes.cheapest.colours.len());
        let plans = Plan::all(few, &self.params);
        let mut tried: Vec<(u64, Plan, First)> = plans
            .into_iter()
            .map(|plan| {
                let (price, first) = self.trial(part, palettes, plan, &mut fitted);
                (price, plan, first)
            })
            .collect();
        crate::sort::by_key(&mut tried, |&(price, _, _)| price);
        tried.truncate(self.params.whole);
        if part.pixels.len() < raster.pixels.len() {
            fitted = None;
        }
        let whole = tried
            .into_iter()
            .map(|(_, plan, first)| self.whole(raster, palettes, plan, first, &mut fitted));
        whole.min_by_key(Sink::len).unwrap_or_default()
    }

    /// Pieces from all over an image that is larger than a plan is tried on, put
    /// together as one, and how wide it is.
    pub(super) fn part(&self, raster: Raster<'_>) -> Option<(Vec<u32>, usize)> {
        /// A piece's sides, and how many are put side by side, or more where the
        /// image is too low for as many rows of them as there are to be.
        const WIDE: usize = 64;
        const HIGH: usize = 16;
        const ACROSS: usize = 8;
        let Raster { pixels, width } = raster;
        if pixels.len() <= self.params.tried {
            return None;
        }
        // Whole pieces: an image narrower than one, or lower, is one piece wide
        // or high.
        let (wide, high) = (WIDE.min(width), HIGH.min(raster.height()));
        let (across, down) = (width / wide, raster.height() / high);
        let pieces = across * down;
        let kept = self.params.tried / (wide * high);
        let rows = (kept / across.min(ACROSS)).clamp(1, down);
        let row = (kept / rows).clamp(1, across);
        let kept = row * rows;
        let mut part = vec![0; kept * wide * high];
        for piece in 0..kept {
            // One from each of as many stretches of them, from no one column.
            let stretch = pieces / kept;
            let from = piece * pieces / kept + piece * 7919 % stretch;
            let (x, y) = (from % across * wide, from / across * high);
            let to = piece / row * high * row * wide + piece % row * wide;
            for line in 0..high {
                let from = &pixels[(y + line) * width + x..][..wide];
                part[to + line * row * wide..][..wide].copy_from_slice(from);
            }
        }
        Some((part, row * wide))
    }

    /// What `raster` costs by `plan`, about, and what to parse it by.
    pub(super) fn trial(
        &self,
        raster: Raster<'_>,
        palettes: Option<&Palettes>,
        plan: Plan,
        fitted: &mut Fitted,
    ) -> (u64, First) {
        let stage = self.transformed(raster, palettes, plan, fitted);
        let prices = Prices::guess(self.log, &stage.pixels);
        let finder = Finder::new(stage.raster(), self.params.trial);
        let one = Groups::one();
        let moves = finder.cheapest(&[prices], &one, &Hits::new(&stage.pixels, 0));
        let sent = Sent {
            raster: stage.raster(),
            moves: &moves,
            cache_bits: self.cache(&stage.pixels, &moves, plan.palette),
        };
        let alphabets = sent.alphabets();
        let counts = one.counts(&sent).swap_remove(0);
        let price = stage.sent.len() * BIT + group_price(self.log, alphabets, &counts);
        let first = First {
            prices: Prices::new(self.log, alphabets, &counts),
            cache_bits: sent.cache_bits,
        };
        (price, first)
    }

    /// The size of colour cache `moves` cost least with. A palette's places are
    /// one symbol each already.
    fn cache(&self, pixels: &[u32], moves: &[Move], palette: bool) -> u32 {
        if palette {
            return 0;
        }
        best_cache(pixels, moves, |alphabets, counts| {
            group_price(self.log, alphabets, counts)
        })
    }

    /// `raster` written by `plan`: parsed, its tiles put in groups and written,
    /// as long as that at the prices of what was written is smaller.
    pub(super) fn whole(
        &self,
        raster: Raster<'_>,
        palettes: Option<&Palettes>,
        plan: Plan,
        first: First,
        fitted: &mut Fitted,
    ) -> Sink {
        let mut stage = self.transformed(raster, palettes, plan, fitted);
        let finder = Finder::new(stage.raster(), self.params.search);
        let mut cache_bits = first.cache_bits;
        let mut prices = vec![first.prices];
        let mut groups = Groups::one();
        let mut best: Option<Sink> = None;
        for _ in 0..self.params.passes {
            let hits = Hits::new(&stage.pixels, cache_bits);
            let moves = finder.cheapest(&prices, &groups, &hits);
            if self.params.passes > 1 {
                cache_bits = self.cache(&stage.pixels, &moves, plan.palette);
            }
            let written = self.caches(cache_bits).into_iter().map(|cache_bits| {
                let sent = Sent {
                    raster: stage.raster(),
                    moves: &moves,
                    cache_bits,
                };
                let groups = part(self.log, &sent, &self.params.parting);
                let mut to = Sink::default();
                let counts = self.entropy_coded(&sent, Some(&groups), &mut to);
                (to, cache_bits, groups, counts)
            });
            let Some((to, size, parted, counts)) = written.min_by_key(|(to, ..)| to.len()) else {
                break;
            };
            if best.as_ref().is_some_and(|best| to.len() >= best.len()) {
                break;
            }
            best = Some(to);
            (cache_bits, groups) = (size, parted);
            let alphabets = Alphabets::new(cache_bits);
            let of = counts.iter();
            prices = of
                .map(|counts| Prices::new(self.log, alphabets, counts))
                .collect();
        }
        if let Some(best) = best {
            stage.sent.append(&best);
        }
        stage.sent
    }

    /// The sizes of colour cache that are weighed with groups of codes, `best`
    /// being the best for one group: each group sends a code word's length for
    /// each place of the cache, so what is best for more is smaller.
    fn caches(&self, best: u32) -> Vec<u32> {
        let mut sizes: Vec<u32> = (0..self.params.caches)
            .map(|less| best.saturating_sub(2 * less))
            .collect();
        if self.params.passes > 1 {
            sizes.push(0);
        }
        sizes.dedup();
        sizes
    }

    /// `raster` when `plan`'s transforms are done, what they send with the bit
    /// that says there are no more.
    fn transformed(
        &self,
        raster: Raster<'_>,
        palettes: Option<&Palettes>,
        plan: Plan,
        fitted: &mut Fitted,
    ) -> Stage {
        let palettes = palettes.filter(|_| plan.palette);
        let mut stage = match (palettes, plan.predicted) {
            (Some(palettes), None) => palettes.cheapest.stage(raster),
            (palettes, Some(start)) => {
                let greened = plan.colour != Colour::Whole;
                let of = (plan.palette, start, greened);
                match fitted {
                    Some((known, stage)) if *known == of => stage.clone(),
                    _ => {
                        *fitted = None;
                        let stage = match palettes {
                            Some(palettes) => {
                                let stage = palettes.chained.stage(raster);
                                self.predicted(stage.raster(), &stage.sent, start, greened)
                            }
                            None => self.predicted(raster, &Sink::default(), start, greened),
                        };
                        *fitted = Some((of, stage.clone()));
                        stage
                    }
                }
            }
            (None, None) => Stage {
                sent: Sink::default(),
                pixels: raster.pixels.to_vec(),
                width: raster.width,
            },
        };
        match plan.colour {
            Colour::Whole => {}
            Colour::LessGreen => {
                begin(SUBTRACT_GREEN, &mut stage.sent);
                for argb in &mut stage.pixels {
                    *argb = less_green(*argb);
                }
            }
            Colour::LessShares => {
                let (blocks, left) = decorrelate(self.log, stage.raster(), &self.params.shares);
                self.blocks(COLOUR, &blocks, &mut stage.sent);
                stage.pixels = left;
            }
        }
        stage.sent.put(0, 1);
        stage
    }

    /// `raster` less what predictors say of it, sent after what `sent` holds.
    fn predicted(&self, raster: Raster<'_>, sent: &Sink, start: Start, greened: bool) -> Stage {
        let (blocks, pixels) = predict(self.log, raster, &self.params.predictors, start, greened);
        let mut sent = sent.clone();
        self.blocks(PREDICTOR, &blocks, &mut sent);
        Stage {
            sent,
            pixels,
            width: raster.width,
        }
    }

    /// The palettes of an image of these `colours`.
    pub(super) fn palettes(&self, colours: &[u32]) -> Palettes {
        let palette = |colours: Vec<u32>| {
            let mut sent = Sink::default();
            begin(COLOUR_INDEXING, &mut sent);
            sent.put(colours.len() as u32 - 1, 8);
            self.small(&differences(&colours), colours.len(), &mut sent);
            Palette { colours, sent }
        };
        let (sorted, chained) = (palette(colours.to_vec()), palette(chained(colours)));
        Palettes {
            cheapest: match chained.sent.len() < sorted.sent.len() {
                true => chained.clone(),
                false => sorted,
            },
            chained,
        }
    }

    /// Sends a transform of `kind` that says something for each block.
    fn blocks(&self, kind: u32, blocks: &Blocks, to: &mut Sink) {
        begin(kind, to);
        to.put(blocks.bits - 2, 3);
        self.small(&blocks.image, blocks.across, to);
    }

    /// Sends a subresolution image, `width` pixels wide.
    fn small(&self, pixels: &[u32], width: usize, to: &mut Sink) {
        let raster = Raster { pixels, width };
        let finder = Finder::new(raster, SMALL);
        let one = Groups::one();
        let mut prices = Prices::guess(self.log, pixels);
        let mut cache_bits = 0;
        let mut best: Option<Sink> = None;
        for _ in 0..2 {
            let hits = Hits::new(pixels, cache_bits);
            let moves = finder.cheapest(&[prices], &one, &hits);
            cache_bits = self.cache(pixels, &moves, false);
            let sent = Sent {
                raster,
                moves: &moves,
                cache_bits,
            };
            let mut sink = Sink::default();
            let counts = self.entropy_coded(&sent, None, &mut sink);
            prices = Prices::new(self.log, sent.alphabets(), &counts[0]);
            if best.as_ref().is_none_or(|best| sink.len() < best.len()) {
                best = Some(sink);
            }
        }
        if let Some(best) = best {
            to.append(&best);
        }
    }

    /// Sends an entropy-coded image (§3.8.3), the main one with its `groups`,
    /// and gives how often each group's symbols are in it.
    pub(super) fn entropy_coded(
        &self,
        sent: &Sent<'_>,
        groups: Option<&Groups>,
        to: &mut Sink,
    ) -> Vec<Vec<u32>> {
        to.put(u32::from(sent.cache_bits > 0), 1);
        if sent.cache_bits > 0 {
            to.put(sent.cache_bits, 4);
        }
        let one = Groups::one();
        if let Some(groups) = groups {
            to.put(u32::from(groups.count > 1), 1);
            if groups.count > 1 {
                let (bits, across, image) = groups.image();
                to.put(bits - 2, 3);
                self.small(&image, across, to);
            }
        }
        let groups = groups.unwrap_or(&one);
        let alphabets = sent.alphabets();
        let counts = groups.counts(sent);
        let codes: Vec<Codes> = counts
            .iter()
            .map(|counts| Codes::write(self.log, alphabets, counts, self.params.evened, to))
            .collect();
        sent.walk(|x, y, token| codes[groups.row(y).of(x)].put(token, to));
        counts
    }
}
