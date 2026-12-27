//! The four transforms (§3.5) as an encoder does them, and what each is done
//! by: a predictor for each block, three multipliers for each block, a palette.
//!
//! What a transform leaves is weighed at what its values cost, each channel by
//! itself, in codes for how often each is there. The predictors themselves are
//! the decoder's (`webp/vp8l.rs`): the two directions have to agree to the bit,
//! and what holds the decoder's reading of them is files that another encoder
//! wrote (`tests/image_fixtures.rs`).

use std::ops::Range;

use crate::prices::{Log, BIT};
use crate::webp::vp8l::{bundled, delta, div_round_up, predictor};

/// §3.5.4: the most colours a palette has.
pub(super) const MAX_COLOURS: usize = 256;
/// A pixel of a subresolution image with nothing in the channels that say
/// something: opaque black.
const NOTHING: u32 = 0xff00_0000;

/// An image: its pixels as ARGB words, row by row, and how many are in a row.
#[derive(Clone, Copy)]
pub(super) struct Raster<'a> {
    pub(super) pixels: &'a [u32],
    pub(super) width: usize,
}

impl Raster<'_> {
    pub(super) fn height(&self) -> usize {
        self.pixels.len() / self.width.max(1)
    }

    /// Takes the pixels of one in `every` of the columns and of the rows given.
    fn gather(
        &self,
        (columns, rows): (Range<usize>, Range<usize>),
        every: usize,
        to: &mut Vec<u32>,
    ) {
        to.clear();
        for y in rows.step_by(every) {
            let row = &self.pixels[y * self.width..][columns.clone()];
            to.extend(row.iter().step_by(every));
        }
    }
}

/// `a` less `b`, channel by channel, modulo 256.
#[inline]
pub(super) fn less(a: u32, b: u32) -> u32 {
    // Two channels at a time, the ones between them set so that none borrows
    // from its neighbour.
    let ag = (a | 0x00ff_00ff).wrapping_sub(b & 0xff00_ff00) & 0xff00_ff00;
    let rb = (a | 0xff00_ff00).wrapping_sub(b & 0x00ff_00ff) & 0x00ff_00ff;
    ag | rb
}

/// §3.5.3: green taken from red and from blue.
#[inline]
pub(super) fn less_green(argb: u32) -> u32 {
    let green = (argb >> 8) & 0xff;
    less(argb, green << 16 | green)
}

// ---- what is left -----------------------------------------------------------

/// How often each value of each channel is there: green, red, blue, alpha.
type Counts = [[u32; 256]; 4];

const NONE: Counts = [[0; 256]; 4];

/// The channels of a pixel, in [`Counts`]' order.
#[inline]
fn channels(argb: u32) -> [usize; 4] {
    let [alpha, red, green, blue] = argb.to_be_bytes().map(usize::from);
    [green, red, blue, alpha]
}

#[inline]
fn count(counts: &mut Counts, argb: u32) {
    for (counts, value) in counts.iter_mut().zip(channels(argb)) {
        counts[value] += 1;
    }
}

/// `counts` spread over the values near each, by how near they are: one that is
/// not there but is close to many that are costs little more than they do, so
/// that a step in the right direction shows as one.
fn spread(counts: &Counts) -> Counts {
    // Nine times all the pixels there may be fit 32 bits.
    const BY: [u32; 5] = [1, 2, 3, 2, 1];
    counts.map(|counts| {
        core::array::from_fn(|value| {
            let near = (value + 254..).zip(BY);
            near.map(|(near, by)| by * counts[near % 256]).sum()
        })
    })
}

/// What each value of each channel costs, in [`Counts`]' order.
struct Residuals([[u32; 256]; 4]);

impl Residuals {
    /// The prices of codes for `counts`. A value that is not there costs what
    /// one that is there once does.
    fn new(log: Log, counts: &Counts) -> Residuals {
        Residuals(counts.map(|counts| {
            let whole = log.of(counts.iter().sum());
            counts.map(|count| (whole - log.of(count)) as u32)
        }))
    }

    #[inline]
    fn price(&self, argb: u32) -> u64 {
        let of = self.0.iter().zip(channels(argb));
        of.map(|(prices, value)| u64::from(prices[value])).sum()
    }
}

// ---- blocks -----------------------------------------------------------------

/// The data of a transform that says something for each block of the image
/// (§3.5.1, §3.5.2): the blocks' side as a power of two, how many are in a row,
/// and what is said, as the pixels of an image.
pub(super) struct Blocks {
    pub(super) bits: u32,
    pub(super) across: usize,
    pub(super) image: Vec<u32>,
}

/// The blocks of an image: their side as a power of two, and how many there are
/// each way.
#[derive(Clone, Copy)]
struct Grid {
    bits: u32,
    across: usize,
    down: usize,
}

impl Grid {
    fn new(raster: Raster<'_>, bits: u32) -> Grid {
        Grid {
            bits,
            across: div_round_up(raster.width, bits),
            down: div_round_up(raster.height(), bits),
        }
    }

    fn len(self) -> usize {
        self.across * self.down
    }

    /// The columns and the rows of block `at`.
    fn block(self, raster: Raster<'_>, at: usize) -> (Range<usize>, Range<usize>) {
        let (x, y) = (at % self.across, at / self.across);
        (
            x << self.bits..((x + 1) << self.bits).min(raster.width),
            y << self.bits..((y + 1) << self.bits).min(raster.height()),
        )
    }

    /// The blocks that block `at` of `coarse`, whose side is twice as long, is
    /// made of: four, or fewer at the edges.
    fn quarters(self, coarse: Grid, at: usize) -> impl Iterator<Item = usize> {
        let (x, y) = (2 * (at % coarse.across), 2 * (at / coarse.across));
        let rows = y..(y + 2).min(self.down);
        rows.flat_map(move |y| (x..(x + 2).min(self.across)).map(move |x| y * self.across + x))
    }

    /// What is said of the block before `at` and of the one above it, one for
    /// the other where there is none, and `none` where there is neither.
    fn beside<T: Copy>(self, said: &[T], at: usize, none: T) -> [T; 2] {
        let left = (at % self.across > 0).then(|| said[at - 1]);
        let above = (at >= self.across).then(|| said[at - self.across]);
        let left = left.or(above).unwrap_or(none);
        [left, above.unwrap_or(left)]
    }
}

// ---- the predictor transform ------------------------------------------------

/// How many modes §3.5.1 has.
pub(super) const MODES: usize = 14;

/// How hard each block's predictor is looked for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Predictors {
    /// The side of the smallest blocks weighed, as a power of two, and how many
    /// sizes, each twice as long a side as the last.
    pub(super) bits: u32,
    pub(super) sizes: u32,
    /// The modes that are tried.
    pub(super) modes: &'static [u32],
    /// How many times all the blocks are gone over, each time at the prices of
    /// what the time before left.
    pub(super) rounds: usize,
}

/// Which mode's prices the blocks' modes are first weighed at, as if it were
/// the only one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    /// The one that leaves values that cost least.
    Entropy,
    /// The one that leaves the most pixels as the pixel before them was left: a
    /// copy sends those, which the prices of values do not show.
    Repeats,
}

/// Runs `$run` with `$name` the constant that `$mode` is, so that each mode has
/// a loop over the pixels of its own.
macro_rules! by_mode {
    ($mode:expr, $name:ident => $run:expr) => {
        by_mode!($mode, $name => $run; 1 2 3 4 5 6 7 8 9 10 11 12 13)
    };
    ($mode:expr, $name:ident => $run:expr; $($number:literal)*) => {
        match $mode {
            $($number => {
                const $name: u32 = $number;
                $run
            })*
            _ => {
                const $name: u32 = 0;
                $run
            }
        }
    };
}

/// Part of an image, as predictors are tried on it.
struct Looked<'a> {
    raster: Raster<'a>,
    columns: Range<usize>,
    rows: Range<usize>,
    /// Whether green is taken from red and blue in what is left.
    greened: bool,
}

impl Looked<'_> {
    /// Visits what mode `MODE` leaves of each pixel, but of those in the first
    /// row and the first column, which every mode predicts alike (§3.5.1).
    #[inline(always)]
    fn left<const MODE: u32>(&self, mut each: impl FnMut(u32)) {
        let Raster { pixels, width } = self.raster;
        let columns = self.columns.start.max(1)..self.columns.end;
        for y in self.rows.start.max(1)..self.rows.end {
            // With the first pixel of the row itself, which stands above and
            // right of the row's last.
            let above = &pixels[(y - 1) * width..=y * width];
            let row = &pixels[y * width..][..width];
            for x in columns.clone() {
                let by = predictor(MODE, row[x - 1], above[x], above[x + 1], above[x - 1]);
                let left = less(row[x], by);
                each(if self.greened { less_green(left) } else { left });
            }
        }
    }

    fn price_by<const MODE: u32>(&self, residuals: &Residuals) -> u64 {
        let mut price = 0;
        self.left::<MODE>(|left| price += residuals.price(left));
        price
    }

    fn count_by<const MODE: u32>(&self, counts: &mut Counts) -> u64 {
        let (mut changes, mut last) = (0, 0);
        self.left::<MODE>(|left| {
            count(counts, left);
            changes += u64::from(left != last);
            last = left;
        });
        changes
    }

    /// What `mode` leaves costs.
    fn price(&self, mode: u32, residuals: &Residuals) -> u64 {
        by_mode!(mode, MODE => self.price_by::<MODE>(residuals))
    }

    /// Counts what `mode` leaves, and gives how many pixels are not left as the
    /// one before was.
    fn count(&self, mode: u32, counts: &mut Counts) -> u64 {
        by_mode!(mode, MODE => self.count_by::<MODE>(counts))
    }
}

/// What each mode costs over a block, in 256ths of a price's unit.
type Modes = [u32; MODES];

/// A mode for each block, and what is left of the image when every pixel's
/// prediction is taken from it. `greened` says that green will be taken from
/// what is left, which is what the modes are then weighed by.
///
/// The blocks are of the size that costs least. What a mode costs over a block
/// is what it does over its quarters, so all the sizes are weighed by one look
/// at the pixels.
pub(super) fn predict(
    log: Log,
    raster: Raster<'_>,
    by: &Predictors,
    start: Start,
    greened: bool,
) -> (Blocks, Vec<u32>) {
    let finest = Grid::new(raster, by.bits);
    let look = |(columns, rows): (Range<usize>, Range<usize>)| Looked {
        raster,
        columns,
        rows,
        greened,
    };
    let whole = look((0..raster.width, 0..raster.height()));
    let first = by.modes.iter().map(|&mode| {
        let mut counts = NONE;
        let changes = whole.count(mode, &mut counts);
        let price = match start {
            Start::Entropy => counts.iter().map(|counts| log.entropy(counts)).sum(),
            Start::Repeats => changes,
        };
        (price, counts)
    });
    let first = first.reduce(|a, b| if b.0 < a.0 { b } else { a });
    let mut residuals = Residuals::new(log, &first.map_or(NONE, |(_, counts)| counts));
    // What a mode costs to say, where no block beside it has it: at first,
    // about what one of a few does. Where pixels are to be left as the ones
    // before them, another mode also ends a copy in each of the block's rows,
    // and the prices of what is left, which do not show that, are not asked
    // again.
    let (change, rounds) = match start {
        Start::Entropy => (2, by.rounds),
        Start::Repeats => (40, 1),
    };
    let mut said = [change * BIT; MODES];
    let (mut grid, mut modes) = (finest, vec![0u32; finest.len()]);
    for round in 0..rounds {
        let of = (0..finest.len()).map(|block| {
            let looked = look(finest.block(raster, block));
            let mut prices: Modes = [u32::MAX; MODES];
            for &mode in by.modes {
                let price = looked.price(mode, &residuals) >> 8;
                prices[mode as usize] = u32::try_from(price).unwrap_or(u32::MAX);
            }
            prices
        });
        let mut prices: Vec<Modes> = of.collect();
        let (mut least, mut size) = (u64::MAX, finest);
        for _ in 0..by.sizes {
            let (price, chosen) = cheapest_modes(size, &prices, &said);
            // As much for larger blocks is less, there being fewer to say.
            if price <= least {
                (least, grid, modes) = (price, size, chosen);
            }
            if size.len() < 2 {
                break;
            }
            let coarse = Grid::new(raster, size.bits + 1);
            let of = (0..coarse.len()).map(|block| {
                let mut sum: Modes = [0; MODES];
                for quarter in size.quarters(coarse, block) {
                    for (sum, &price) in sum.iter_mut().zip(&prices[quarter]) {
                        *sum = sum.saturating_add(price);
                    }
                }
                sum
            });
            prices = of.collect();
            size = coarse;
        }
        if round + 1 < rounds {
            let mut counts = NONE;
            let mut used = [0u32; MODES];
            for (block, &mode) in modes.iter().enumerate() {
                used[mode as usize] += 1;
                look(grid.block(raster, block)).count(mode, &mut counts);
            }
            residuals = Residuals::new(log, &counts);
            let whole = log.of(used.iter().sum());
            said = used.map(|used| whole - log.of(used));
        }
    }

    let mut out = Vec::with_capacity(raster.pixels.len());
    for (y, row) in raster.pixels.chunks_exact(raster.width).enumerate() {
        let modes = &modes[(y >> grid.bits) * grid.across..];
        let row = row.iter().enumerate();
        out.extend(
            row.map(|(x, &argb)| less(argb, predicted(raster, x, y, modes[x >> grid.bits]))),
        );
    }
    let image = modes.iter().map(|&mode| NOTHING | mode << 8);
    let blocks = Blocks {
        bits: grid.bits,
        across: grid.across,
        image: image.collect(),
    };
    (blocks, out)
}

/// What §3.5.1 predicts for the pixel in column `x` of row `y` by `mode`: for
/// the pixels of the first row and the first column, what it does by any.
#[inline]
fn predicted(raster: Raster<'_>, x: usize, y: usize, mode: u32) -> u32 {
    let Raster { pixels, width } = raster;
    let at = y * width + x;
    match (x, y) {
        (0, 0) => NOTHING,
        (_, 0) => pixels[at - 1],
        (0, _) => pixels[at - width],
        _ => {
            let [above_left, above, above_right] = [at - width - 1, at - width, at - width + 1];
            predictor(
                mode,
                pixels[at - 1],
                pixels[above],
                pixels[above_right],
                pixels[above_left],
            )
        }
    }
}

/// The mode for each block of `grid` that costs least with what it does to say
/// it, which is nothing for that of a block beside; and what they cost
/// together.
fn cheapest_modes(grid: Grid, prices: &[Modes], said: &[u64; MODES]) -> (u64, Vec<u32>) {
    let mut modes: Vec<u32> = Vec::with_capacity(prices.len());
    let mut total = 0;
    for (block, prices) in prices.iter().enumerate() {
        let beside = grid.beside(&modes, block, 0);
        let of = (0..).zip(prices.iter().zip(said));
        let of = of.map(|(mode, (&price, &said))| {
            let said = if beside.contains(&mode) { 0 } else { said };
            ((u64::from(price) << 8) + said, mode)
        });
        let (price, mode) = of.min().unwrap_or_default();
        total += price;
        modes.push(mode);
    }
    (total, modes)
}

// ---- the colour transform ---------------------------------------------------

/// How hard each block's three multipliers are looked for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shares {
    /// The side of the smallest blocks weighed, as a power of two, and how many
    /// sizes, each twice as long a side as the last.
    pub(super) bits: u32,
    pub(super) sizes: u32,
    /// Of a block's columns and rows, one in how many is looked at.
    pub(super) every: usize,
    /// How many times all the blocks are gone over, each time at the prices of
    /// what the time before left.
    pub(super) rounds: usize,
    /// The smallest step a multiplier is moved by.
    pub(super) step: i32,
}

/// §3.5.2's three multipliers, each in thirty-seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Multipliers {
    pub(super) green_to_red: i32,
    pub(super) green_to_blue: i32,
    pub(super) red_to_blue: i32,
}

impl Multipliers {
    /// What takes green from both, as §3.5.3 does.
    const GREEN: Multipliers = Multipliers::new(32, 32, 0);
    /// What takes green from red, and red from blue.
    const RED: Multipliers = Multipliers::new(32, 0, 32);
    /// What takes nothing.
    const NOTHING: Multipliers = Multipliers::new(0, 0, 0);
    /// Those that suit many pictures.
    const COMMON: [Multipliers; 3] = [Self::GREEN, Self::RED, Self::NOTHING];

    pub(super) const fn new(green_to_red: i32, green_to_blue: i32, red_to_blue: i32) -> Self {
        Multipliers {
            green_to_red,
            green_to_blue,
            red_to_blue,
        }
    }

    /// Red with its share of green taken from it.
    #[inline]
    fn red(green_to_red: i32, argb: u32) -> usize {
        let (red, green) = ((argb >> 16) & 0xff, (argb >> 8) & 0xff);
        ((red as i32 - delta(green_to_red as u32, green)) & 0xff) as usize
    }

    /// Blue with its shares of green and of red, as it was, taken from it.
    #[inline]
    fn blue(self, argb: u32) -> usize {
        let (red, green, blue) = ((argb >> 16) & 0xff, (argb >> 8) & 0xff, argb & 0xff);
        let shares = delta(self.green_to_blue as u32, green) + delta(self.red_to_blue as u32, red);
        ((blue as i32 - shares) & 0xff) as usize
    }

    #[inline]
    pub(super) fn applied(self, argb: u32) -> u32 {
        let red = Multipliers::red(self.green_to_red, argb) as u32;
        argb & 0xff00_ff00 | red << 16 | self.blue(argb) as u32
    }

    /// The three as a pixel of the transform's image.
    fn pixel(self) -> u32 {
        let byte = |multiplier: i32| u32::from(multiplier as u8);
        NOTHING
            | byte(self.red_to_blue) << 16
            | byte(self.green_to_blue) << 8
            | byte(self.green_to_red)
    }

    /// With each moved by a step, and held to what a byte says.
    fn moved(self, by: Multipliers) -> Multipliers {
        let held = |multiplier: i32, by: i32| (multiplier + by).clamp(-128, 127);
        Multipliers::new(
            held(self.green_to_red, by.green_to_red),
            held(self.green_to_blue, by.green_to_blue),
            held(self.red_to_blue, by.red_to_blue),
        )
    }
}

/// What multipliers are weighed at.
struct Scales {
    residuals: Residuals,
    /// What each value of each multiplier costs to say, where no block beside
    /// has the three: red's channel in the image, green's and blue's.
    said: [[u64; 256]; 3],
}

impl Scales {
    fn red(&self, block: &[u32], by: Multipliers) -> u64 {
        let of = block
            .iter()
            .map(|&argb| Multipliers::red(by.green_to_red, argb));
        of.map(|red| u64::from(self.residuals.0[1][red])).sum()
    }

    fn blue(&self, block: &[u32], by: Multipliers) -> u64 {
        let of = block.iter().map(|&argb| by.blue(argb));
        of.map(|blue| u64::from(self.residuals.0[2][blue])).sum()
    }

    /// What `block` costs by some multipliers, but for saying them.
    fn both(&self, block: &[u32], by: Multipliers) -> u64 {
        self.red(block, by) + self.blue(block, by)
    }

    fn saying(&self, by: Multipliers) -> u64 {
        let [_, red, green, blue] = by.pixel().to_be_bytes().map(usize::from);
        self.said[0][red] + self.said[1][green] + self.said[2][blue]
    }

    /// The multipliers that suit `block` best, from the best of those that suit
    /// many and of those `beside` it: red's, and then blue's two.
    fn fitted(&self, block: &[u32], beside: [Multipliers; 2], least: i32) -> Multipliers {
        let ([left, above], [green, red, nothing]) = (beside, Multipliers::COMMON);
        let from = [green, red, nothing, left, above];
        let red = |by| self.red(block, by);
        let steps = [Multipliers::new(-1, 0, 0), Multipliers::new(1, 0, 0)];
        let reds = descend(from, steps, least, red);
        let blue = |by| self.blue(block, by);
        let steps = [
            Multipliers::new(0, -1, 0),
            Multipliers::new(0, 1, 0),
            Multipliers::new(0, 0, -1),
            Multipliers::new(0, 0, 1),
        ];
        let blues = descend(from, steps, least, blue);
        Multipliers {
            green_to_red: reds.green_to_red,
            ..blues
        }
    }
}

/// The cheapest by `price` of `from`, moved along `steps` as long as that makes
/// it cheaper: by sixteen of each at a time, and then by half as many, down to
/// `least`, a few times each.
fn descend<const N: usize>(
    from: [Multipliers; 5],
    steps: [Multipliers; N],
    least: i32,
    price: impl Fn(Multipliers) -> u64,
) -> Multipliers {
    /// The most moves by one step, which bounds the search.
    const MOVES: usize = 4;
    let cheapest = |of: &[Multipliers]| {
        let of = of.iter().map(|&by| (price(by), by));
        of.reduce(|a, b| if b.0 < a.0 { b } else { a })
    };
    let Some((mut paid, mut best)) = cheapest(&from) else {
        return Multipliers::NOTHING;
    };
    let mut size = 16;
    while size >= least {
        let by = steps.map(|step| {
            let of = |multiplier: i32| multiplier * size;
            let step = Multipliers::new(
                of(step.green_to_red),
                of(step.green_to_blue),
                of(step.red_to_blue),
            );
            move |from: Multipliers| from.moved(step)
        });
        for _ in 0..MOVES {
            match cheapest(&by.each_ref().map(|by| by(best))) {
                Some((less, by)) if less < paid => (paid, best) = (less, by),
                _ => break,
            }
        }
        size /= 2;
    }
    best
}

/// Three multipliers for each block, and the image with the shares they say
/// taken from its red and its blue.
///
/// The blocks are of the size that costs least: the smallest are fitted, and
/// one of the next size takes the best of its quarters' multipliers.
pub(super) fn decorrelate(log: Log, raster: Raster<'_>, by: &Shares) -> (Blocks, Vec<u32>) {
    let mut block = Vec::new();
    // First at the prices of the three that would serve all of the image best.
    raster.gather((0..raster.width, 0..raster.height()), by.every, &mut block);
    let first = Multipliers::COMMON.map(|multipliers| {
        let mut counts = NONE;
        for &argb in &block {
            count(&mut counts, multipliers.applied(argb));
        }
        let price: u64 = counts.iter().map(|counts| log.entropy(counts)).sum();
        (price, multipliers, counts)
    });
    let first = first
        .into_iter()
        .reduce(|a, b| if b.0 < a.0 { b } else { a });
    let (_, first, mut counts) = first.unwrap_or((0, Multipliers::GREEN, NONE));
    let finest = Grid::new(raster, by.bits);
    let (mut grid, mut chosen) = (finest, vec![first; finest.len()]);
    let mut said = [[4 * BIT; 256]; 3];
    for _ in 0..by.rounds {
        let scales = Scales {
            residuals: Residuals::new(log, &spread(&counts)),
            said,
        };
        let (mut least, mut size) = (u64::MAX, finest);
        let mut finer: Option<(Grid, Vec<Multipliers>)> = None;
        for _ in 0..by.sizes {
            let mut total = 0;
            let mut these: Vec<Multipliers> = Vec::with_capacity(size.len());
            for at in 0..size.len() {
                raster.gather(size.block(raster, at), by.every, &mut block);
                let beside = size.beside(&these, at, Multipliers::GREEN);
                let paid = |by: Multipliers| (scales.both(&block, by) + scales.saying(by), by);
                let of = match &finer {
                    None => Some(paid(scales.fitted(&block, beside, by.step))),
                    Some((grid, of)) => {
                        let of = grid.quarters(size, at).map(|quarter| paid(of[quarter]));
                        of.reduce(|a, b| if b.0 < a.0 { b } else { a })
                    }
                };
                // Those of a block beside cost nothing to say.
                let beside = beside.map(|by| (scales.both(&block, by), by));
                let of = beside.into_iter().chain(of);
                let cheapest = of.reduce(|a, b| if b.0 < a.0 { b } else { a });
                let (price, by) = cheapest.unwrap_or((0, Multipliers::GREEN));
                total += price;
                these.push(by);
            }
            if total <= least {
                (least, grid) = (total, size);
                chosen.clone_from(&these);
            }
            if size.len() < 2 {
                break;
            }
            finer = Some((size, these));
            size = Grid::new(raster, size.bits + 1);
        }
        counts = NONE;
        let mut used = [[0u32; 256]; 3];
        for (at, multipliers) in chosen.iter().enumerate() {
            raster.gather(grid.block(raster, at), by.every, &mut block);
            for &argb in &block {
                count(&mut counts, multipliers.applied(argb));
            }
            let [_, said @ ..] = multipliers.pixel().to_be_bytes().map(usize::from);
            for (used, said) in used.iter_mut().zip(said) {
                used[said] += 1;
            }
        }
        said = used.map(|used| {
            let whole = log.of(used.iter().sum());
            used.map(|used| whole - log.of(used))
        });
    }

    let mut out = Vec::with_capacity(raster.pixels.len());
    for (y, row) in raster.pixels.chunks_exact(raster.width).enumerate() {
        let chosen = &chosen[(y >> grid.bits) * grid.across..];
        let row = row.iter().enumerate();
        out.extend(row.map(|(x, &argb)| chosen[x >> grid.bits].applied(argb)));
    }
    let image = chosen.iter().map(|by| by.pixel());
    let blocks = Blocks {
        bits: grid.bits,
        across: grid.across,
        image: image.collect(),
    };
    (blocks, out)
}

// ---- the colour indexing transform ------------------------------------------

/// The colours of `pixels`, the lowest first, if they are few enough for a
/// palette (§3.5.4).
pub(super) fn colours(pixels: &[u32]) -> Option<Vec<u32>> {
    let mut places = Places::new();
    let mut last = None;
    for &argb in pixels {
        if last != Some(argb) {
            last = Some(argb);
            if places.enter(argb) > MAX_COLOURS {
                return None;
            }
        }
    }
    let mut colours = places.colours;
    crate::sort::by_key(&mut colours, |&argb| argb);
    Some(colours)
}

/// Colours in the order they were entered, found again by their hash.
struct Places {
    /// One more than a colour's place, or nought.
    slots: Vec<u16>,
    colours: Vec<u32>,
}

impl Places {
    /// The slots, as a power of two: four for each colour there may be, so that
    /// one is always free.
    const BITS: u32 = 10;

    fn new() -> Places {
        Places {
            slots: vec![0; 1 << Self::BITS],
            colours: Vec::with_capacity(MAX_COLOURS + 1),
        }
    }

    /// The slot `argb` is in, or the one it goes in.
    fn slot(&self, argb: u32) -> usize {
        let mut slot = (argb.wrapping_mul(0x9E37_79B1) >> (32 - Self::BITS)) as usize;
        loop {
            match self.slots[slot] {
                0 => return slot,
                entered if self.colours[usize::from(entered) - 1] == argb => return slot,
                _ => slot = (slot + 1) % self.slots.len(),
            }
        }
    }

    /// Enters `argb` if it is new, and gives how many there are.
    fn enter(&mut self, argb: u32) -> usize {
        let slot = self.slot(argb);
        if self.slots[slot] == 0 {
            self.colours.push(argb);
            self.slots[slot] = self.colours.len() as u16;
        }
        self.colours.len()
    }

    /// The place of a colour that has been entered.
    fn of(&self, argb: u32) -> u32 {
        u32::from(self.slots[self.slot(argb)]).saturating_sub(1)
    }
}

/// `colours`, each after the one it is nearest to of those before it that has
/// none after it yet, from the first on: a palette is sent as differences, and
/// predictors over its places find like colours beside one another.
pub(super) fn chained(colours: &[u32]) -> Vec<u32> {
    let mut left = colours.to_vec();
    let mut out = Vec::with_capacity(left.len());
    let mut last = 0;
    while !left.is_empty() {
        let nearest = (0..left.len()).min_by_key(|&at| apart(left[at], last));
        last = left.remove(nearest.unwrap_or(0));
        out.push(last);
    }
    out
}

/// How far two colours are apart, all four channels together, each the shorter
/// way round.
fn apart(a: u32, b: u32) -> u32 {
    let by = less(a, b).to_be_bytes();
    by.iter()
        .map(|&by| u32::from(by.min(by.wrapping_neg())))
        .sum()
}

/// A palette as it is sent: each colour less the one before.
pub(super) fn differences(colours: &[u32]) -> Vec<u32> {
    let mut before = 0;
    let of = colours.iter();
    of.map(|&argb| less(argb, core::mem::replace(&mut before, argb)))
        .collect()
}

/// `raster` as its pixels' places in `colours`, two, four or eight to a pixel
/// where those are few, and how wide it is then.
pub(super) fn indexed(raster: Raster<'_>, colours: &[u32]) -> (Vec<u32>, usize) {
    let bits = bundled(colours.len());
    let depth = 8 >> bits;
    let mut places = Places::new();
    for &argb in colours {
        places.enter(argb);
    }
    let mut out = Vec::with_capacity(raster.pixels.len().div_ceil(1 << bits));
    for row in raster.pixels.chunks_exact(raster.width) {
        out.extend(row.chunks(1 << bits).map(|pixels| {
            // The first of them in the lowest bits.
            let of = (0..).zip(pixels);
            let green = of.fold(0, |green, (at, &argb)| {
                green | places.of(argb) << (at * depth)
            });
            NOTHING | green << 8
        }));
    }
    (out, div_round_up(raster.width, bits))
}
