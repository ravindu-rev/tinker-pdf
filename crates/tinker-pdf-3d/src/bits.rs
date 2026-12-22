//! One block's numbers, as clause 9 lays them out and clause 10 codes them.
//!
//! A block's data is one stream of bits, the least significant of a byte
//! first, that a range coder of sixteen bits wrote and whose state begins
//! again with every block. Every number goes through it: a *plain* one as
//! symbols of eight bits each as likely as any other, which a fresh state
//! writes as the bytes they are, and a *compressed* one as one symbol of its
//! context. The arithmetic is that of the standard's own listing (Annex A), to
//! the bit.
//!
//! A declaration holds plain numbers alone, so [`Fields`] reads it as the bytes
//! it is. [`Bits`] reads what holds compressed ones.

use std::ops::Range;

use crate::budget::Budget;
use crate::scene::{Bounds, Name, Refused, Sphere};

/// The widest static context that is compressed. A number of a wider one is
/// written plainly (10.4).
const WIDEST: u32 = 0x3FFE;

/// How much an adaptive context counts before it halves its counts.
const FULL: u32 = 0x1FFF;

/// The symbols from here on are never counted.
const UNCOUNTED: u32 = 0xFFFF;

/// Plain numbers, one after another (10.4.2).
pub(crate) trait Numbers {
    fn u8(&mut self) -> Result<u8, Refused>;

    fn u16(&mut self) -> Result<u16, Refused> {
        Ok(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }

    fn u32(&mut self) -> Result<u32, Refused> {
        Ok(u32::from(self.u16()?) | u32::from(self.u16()?) << 16)
    }

    fn u64(&mut self) -> Result<u64, Refused> {
        Ok(u64::from(self.u32()?) | u64::from(self.u32()?) << 32)
    }

    fn i16(&mut self) -> Result<i16, Refused> {
        Ok(self.u16()? as i16)
    }

    fn i32(&mut self) -> Result<i32, Refused> {
        Ok(self.u32()? as i32)
    }

    fn f32(&mut self) -> Result<f32, Refused> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn f64(&mut self) -> Result<f64, Refused> {
        Ok(f64::from_bits(self.u64()?))
    }

    fn floats<const N: usize>(&mut self) -> Result<[f32; N], Refused> {
        let mut all = [0.0; N];
        for one in &mut all {
            *one = self.f32()?;
        }
        Ok(all)
    }

    /// A string: how many bytes it has, then those bytes.
    fn name(&mut self) -> Result<Name, Refused> {
        let mut bytes = Vec::new();
        for _ in 0..self.u16()? {
            bytes.push(self.u8()?);
        }
        Ok(Name::from(bytes))
    }
}

/// The plain numbers of part of a file.
#[derive(Clone, Debug)]
pub(crate) struct Fields<'b> {
    file: &'b [u8],
    /// Where the next number is in the file.
    at: usize,
    end: usize,
}

impl<'b> Fields<'b> {
    /// The numbers of `part` of a file, as far as the file goes.
    pub(crate) fn new(file: &'b [u8], part: Range<usize>) -> Fields<'b> {
        let end = part.end.min(file.len());
        Fields {
            file,
            at: part.start.min(end),
            end,
        }
    }

    /// Where the bytes not yet read are in the file.
    pub(crate) fn rest(&self) -> Range<usize> {
        self.at..self.end
    }

    /// Passes over what pads the bytes read from `start` on to four.
    pub(crate) fn pad(&mut self, start: usize) {
        let over = (self.at - start) % 4;
        if over > 0 {
            self.at = (self.at + 4 - over).min(self.end);
        }
    }

    /// The flags that say which bounds a file gives of a thing, and those
    /// bounds (9.4.2.2 to 9.4.2.4, 9.4.3.3 to 9.4.3.5).
    pub(crate) fn bounds(&mut self) -> Result<Bounds, Refused> {
        let given = self.u32()?;
        let mut bounds = Bounds::default();
        if given & 1 != 0 {
            bounds.sphere = Some(Sphere {
                centre: self.floats()?,
                radius: self.f32()?,
            });
        }
        if given & 2 != 0 {
            bounds.corners = Some([self.floats()?, self.floats()?]);
        }
        Ok(bounds)
    }
}

impl Numbers for Fields<'_> {
    fn u8(&mut self) -> Result<u8, Refused> {
        if self.at >= self.end {
            return Err(Refused::CutOff);
        }
        let byte = *self.file.get(self.at).ok_or(Refused::CutOff)?;
        self.at += 1;
        Ok(byte)
    }
}

/// An adaptive context of a block, by a number of the block's own kind.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context(pub(crate) usize);

/// The numbers of a block that holds compressed ones.
#[derive(Debug)]
pub(crate) struct Bits<'b> {
    coder: Coder<'b>,
    /// Whether the file writes every number plainly (9.4.1.2).
    plain: bool,
    contexts: Vec<Option<Box<Histogram>>>,
    pub(crate) budget: &'b mut Budget,
}

impl<'b> Bits<'b> {
    pub(crate) fn new(data: &'b [u8], plain: bool, budget: &'b mut Budget) -> Bits<'b> {
        Bits {
            coder: Coder::new(data),
            plain,
            contexts: Vec::new(),
            budget,
        }
    }

    /// A number under `count`, of the static context of that range: a place in
    /// a list that long.
    pub(crate) fn under(&mut self, count: u32) -> Result<u32, Refused> {
        if self.plain || count > WIDEST {
            let value = self.u32()?;
            return if value < count {
                Ok(value)
            } else {
                Err(Refused::Broken)
            };
        }
        if count == 0 {
            return Err(Refused::Broken);
        }
        self.budget.step(1)?;
        self.coder.even(count)
    }

    /// A number of eight bits in an adaptive context.
    pub(crate) fn adaptive_u8(&mut self, context: Context) -> Result<u8, Refused> {
        match self.known(context)? {
            Some(value) => Ok(value as u8),
            None => {
                let value = self.u8()?;
                self.learn(context, u32::from(value));
                Ok(value)
            }
        }
    }

    /// A number of sixteen bits in an adaptive context.
    pub(crate) fn adaptive_u16(&mut self, context: Context) -> Result<u16, Refused> {
        match self.known(context)? {
            Some(value) => Ok(value as u16),
            None => {
                let value = self.u16()?;
                self.learn(context, u32::from(value));
                Ok(value)
            }
        }
    }

    /// A number of thirty-two bits in an adaptive context.
    pub(crate) fn adaptive_u32(&mut self, context: Context) -> Result<u32, Refused> {
        match self.known(context)? {
            Some(value) => Ok(value),
            None => {
                let value = self.u32()?;
                self.learn(context, value);
                Ok(value)
            }
        }
    }

    /// Numbers told by how each differs from what is expected of it: the signs
    /// of the differences, a bit for each, and then how many steps each is.
    pub(crate) fn differing<const N: usize>(
        &mut self,
        signs: Context,
        sizes: [Context; N],
        expected: [f32; N],
        step: f32,
    ) -> Result<[f32; N], Refused> {
        let signs = self.adaptive_u8(signs)?;
        let mut found = expected;
        for (at, (one, size)) in found.iter_mut().zip(sizes).enumerate() {
            let steps = self.adaptive_u32(size)?;
            *one = stepped(*one, signs >> at & 1 != 0, steps, step);
        }
        Ok(found)
    }

    /// Whether the data ends here, as that of a block of compressed numbers
    /// does: with a nought of thirty-two bits, which brings out what the coder
    /// still holds, and no more after it than fills up the last word. Where no
    /// number is compressed there is nothing to bring out, and the nought may
    /// be missing.
    pub(crate) fn ended(&mut self) -> bool {
        self.plain && self.coder.left() == 0 || self.u32() == Ok(0) && self.coder.left() < 32
    }

    /// The next number of a context where it has met it before, and nothing
    /// where the number is written plainly after this.
    fn known(&mut self, context: Context) -> Result<Option<u32>, Refused> {
        if self.plain {
            return Ok(None);
        }
        self.budget.step(1)?;
        if self.contexts.len() <= context.0 {
            self.contexts.resize_with(context.0 + 1, || None);
        }
        let Some(slot) = self.contexts.get_mut(context.0) else {
            return Ok(None);
        };
        let seen = slot.get_or_insert_with(Box::default);
        let place = self.coder.place(seen.total);
        let found = seen.find(place);
        self.coder.narrow(found.below, found.count, seen.total)?;
        seen.add(found.symbol);
        Ok(found.symbol.checked_sub(1))
    }

    /// Counts a number its context had not met.
    fn learn(&mut self, context: Context, value: u32) {
        if let Some(Some(seen)) = self.contexts.get_mut(context.0) {
            seen.add(value.wrapping_add(1));
        }
    }
}

impl Numbers for Bits<'_> {
    fn u8(&mut self) -> Result<u8, Refused> {
        if let Some(byte) = self.coder.whole_byte() {
            return byte;
        }
        self.budget.step(1)?;
        Ok((self.coder.even(256)? as u8).reverse_bits())
    }
}

/// A number written as so many steps from where it was expected (clause 5's
/// inverse quantisation).
pub(crate) fn stepped(expected: f32, negative: bool, steps: u32, step: f32) -> f32 {
    let by = f64::from(steps) * f64::from(step);
    let by = if negative { -by } else { by };
    (f64::from(expected) + by) as f32
}

/// The range coder's reading side.
#[derive(Debug)]
struct Coder<'b> {
    data: &'b [u8],
    /// How many bits of the data are read for good.
    position: u64,
    /// The interval the bits from here on lie in, both ends of it included.
    low: u32,
    high: u32,
    /// How many bits after the next are put off: they are the next bit's
    /// opposite, whichever that turns out to be.
    put_off: u64,
}

impl<'b> Coder<'b> {
    fn new(data: &'b [u8]) -> Coder<'b> {
        Coder {
            data,
            position: 0,
            low: 0,
            high: 0xFFFF,
            put_off: 0,
        }
    }

    /// How many bits of the data are not read for good.
    fn left(&self) -> u64 {
        (self.data.len() as u64 * 8).saturating_sub(self.position)
    }

    /// A plain byte read from a state as good as fresh, which writes it as it
    /// is; nothing in any other state.
    fn whole_byte(&mut self) -> Option<Result<u8, Refused>> {
        if (self.low, self.high, self.put_off, self.position % 8) != (0, 0xFFFF, 0, 0) {
            return None;
        }
        let byte = usize::try_from(self.position / 8)
            .ok()
            .and_then(|at| self.data.get(at));
        self.position += 8;
        Some(byte.copied().ok_or(Refused::CutOff))
    }

    /// Sixteen bits from the `at`th on, the first the most significant. Bits
    /// past the end of the data are nought.
    fn peek(&self, at: u64) -> u32 {
        let rest = usize::try_from(at / 8)
            .ok()
            .and_then(|byte| self.data.get(byte..))
            .unwrap_or(&[]);
        let mut three = [0; 3];
        for (to, from) in three.iter_mut().zip(rest) {
            *to = *from;
        }
        let [a, b, c] = three.map(u32::from);
        let bits = (a | b << 8 | c << 16) >> (at % 8);
        u32::from((bits as u16).reverse_bits())
    }

    /// The sixteen bits the next symbol is told by: the next bit, and fifteen
    /// from past the ones put off.
    fn code(&self) -> u32 {
        let next = self.peek(self.position);
        if self.put_off == 0 {
            return next;
        }
        next & 0x8000 | self.peek(self.position + 1 + self.put_off) >> 1
    }

    /// How much of a context's whole count comes before the next symbol's own
    /// place in it. `total` is not nought, and no more than [`WIDEST`].
    fn place(&self, total: u32) -> u32 {
        let range = self.high + 1 - self.low;
        (total * (1 + self.code() - self.low) - 1) / range
    }

    /// Reads for good the symbol that `count` of `total` are, with `below`
    /// before it.
    fn narrow(&mut self, below: u32, count: u32, total: u32) -> Result<(), Refused> {
        let range = self.high + 1 - self.low;
        let high = self.low + range * (below + count) / total - 1;
        let low = self.low + range * below / total;

        // The leading bits both ends agree on are read, with the ones put off.
        let same = ((low ^ high) as u16).leading_zeros();
        if same > 0 {
            self.position += u64::from(same) + self.put_off;
            self.put_off = 0;
        }
        let low = (low << same) & 0xFFFF;
        let high = ((high << same) | ((1 << same) - 1)) & 0xFFFF;

        // Where the two close in on the middle from either side, the bits
        // after the first are put off until the first is told.
        let near = ((low & !high) << 17).leading_ones();
        self.put_off += u64::from(near);
        self.low = (low << near) & 0x7FFF;
        self.high = ((high << near) | ((1 << near) - 1) | 0x8000) & 0xFFFF;

        if self.position > self.data.len() as u64 * 8 {
            return Err(Refused::CutOff);
        }
        Ok(())
    }

    /// A number under `count`, each as likely as any other.
    fn even(&mut self, count: u32) -> Result<u32, Refused> {
        let value = self.place(count);
        self.narrow(value, 1, count)?;
        Ok(value)
    }
}

/// What an adaptive context has seen: symbol nought is the escape, and every
/// other symbol a number and one.
///
/// The counts are kept as trees of sums, one over pages of 256 symbols and one
/// in each page, and a page is made when a symbol of it is first met: a symbol
/// costs a few steps whatever its size, and a stray large one costs its page.
#[derive(Debug)]
struct Histogram {
    total: u32,
    /// The sums over whole pages.
    sums: Sums,
    /// The slot of each page in `pages`. Nought is the first page's, which is
    /// always there, and says of any other that it is not made.
    slots: [u8; 256],
    pages: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    counts: [u16; 256],
    sums: Sums,
}

/// A symbol where a context has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Found {
    symbol: u32,
    /// The counts of the symbols before it, together.
    below: u32,
    count: u32,
}

impl Default for Histogram {
    /// A context nothing was read in: the escape counted once.
    fn default() -> Histogram {
        let mut first = Page::default();
        first.counts[0] = 1;
        first.sums.raise(0);
        let mut sums = Sums::default();
        sums.raise(0);
        Histogram {
            total: 1,
            sums,
            slots: [0; 256],
            pages: vec![first],
        }
    }
}

impl Default for Page {
    fn default() -> Page {
        Page {
            counts: [0; 256],
            sums: Sums::default(),
        }
    }
}

impl Histogram {
    /// The symbol that has the `place`th of all that was counted.
    fn find(&self, place: u32) -> Found {
        let (page, rest) = self.sums.find(place as u16);
        let slot = self.slots.get(page).copied().unwrap_or(0);
        let Some(held) = self.pages.get(usize::from(slot)) else {
            return Found {
                symbol: 0,
                below: 0,
                count: 1,
            };
        };
        let (at, rest) = held.sums.find(rest);
        Found {
            symbol: (page << 8 | at) as u32,
            below: place - u32::from(rest),
            count: u32::from(held.counts[at & 255]),
        }
    }

    /// Counts a symbol once more, first halving every count of a context that
    /// has counted its fill.
    fn add(&mut self, symbol: u32) {
        if symbol >= UNCOUNTED {
            return;
        }
        if self.total >= FULL {
            self.halve();
        }
        let page = (symbol >> 8 & 255) as usize;
        let at = (symbol & 255) as usize;
        if page > 0 && self.slots[page] == 0 {
            self.slots[page] = self.pages.len() as u8;
            self.pages.push(Page::default());
        }
        if let Some(held) = self.pages.get_mut(usize::from(self.slots[page])) {
            held.counts[at] += 1;
            held.sums.raise(at);
            self.sums.raise(page);
            self.total += 1;
        }
    }

    fn halve(&mut self) {
        let mut totals = [0; 256];
        for (page, total) in totals.iter_mut().enumerate() {
            let slot = self.slots[page];
            if page > 0 && slot == 0 {
                continue;
            }
            if let Some(held) = self.pages.get_mut(usize::from(slot)) {
                for count in &mut held.counts {
                    *count /= 2;
                }
                if page == 0 {
                    // The escape keeps the one it began with.
                    held.counts[0] += 1;
                }
                held.sums = Sums::of(&held.counts);
                *total = held.counts.iter().sum();
            }
        }
        self.sums = Sums::of(&totals);
        self.total = totals.iter().copied().map(u32::from).sum();
    }
}

/// 256 counts as a tree of sums: the `n`th holds the counts of as many places
/// up to and including the one before `n` as the lowest bit of `n` is worth.
#[derive(Clone, Copy, Debug)]
struct Sums([u16; 256]);

impl Default for Sums {
    fn default() -> Sums {
        Sums([0; 256])
    }
}

impl Sums {
    fn of(counts: &[u16; 256]) -> Sums {
        let mut sums = [0; 256];
        for node in 1..256 {
            sums[node] += counts[node - 1];
            let above = node + (node & node.wrapping_neg());
            if above < 256 {
                sums[above] += sums[node];
            }
        }
        Sums(sums)
    }

    /// Counts one more at a place.
    fn raise(&mut self, place: usize) {
        let mut node = place + 1;
        while node < 256 {
            self.0[node] += 1;
            node += node & node.wrapping_neg();
        }
    }

    /// The place the `rest`th of everything counted is at, and how many of
    /// that place's own come before it.
    fn find(&self, mut rest: u16) -> (usize, u16) {
        let mut place = 0;
        for step in [128, 64, 32, 16, 8, 4, 2, 1] {
            let sum = self.0[place + step];
            if sum <= rest {
                place += step;
                rest -= sum;
            }
        }
        (place, rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::{Noise, Writer};

    #[test]
    fn a_plain_number_is_the_bytes_it_is() {
        let mut writer = Writer::default();
        writer.u8(0x5A).u16(0x1234).u32(0xDEAD_BEEF).f32(-2.5);
        writer.string("Cube");
        let written = writer.data();
        let mut stated = vec![0x5A, 0x34, 0x12, 0xEF, 0xBE, 0xAD, 0xDE];
        stated.extend((-2.5f32).to_le_bytes());
        stated.extend([4, 0]);
        stated.extend(b"Cube");
        assert_eq!(written, stated);

        let mut budget = Budget::new();
        let mut bits = Bits::new(&stated, false, &mut budget);
        assert_eq!(bits.u8(), Ok(0x5A));
        assert_eq!(bits.u16(), Ok(0x1234));
        assert_eq!(bits.u32(), Ok(0xDEAD_BEEF));
        assert_eq!(bits.f32(), Ok(-2.5));
        assert_eq!(bits.name(), Ok(Name::from("Cube")));
        assert_eq!(bits.u8(), Err(Refused::CutOff));

        let mut fields = Fields::new(&stated, 0..stated.len());
        assert_eq!(fields.u8(), Ok(0x5A));
        assert_eq!(fields.u16(), Ok(0x1234));
        assert_eq!(fields.u32(), Ok(0xDEAD_BEEF));
        assert_eq!(fields.f32(), Ok(-2.5));
        assert_eq!(fields.name(), Ok(Name::from("Cube")));
        assert_eq!(fields.u8(), Err(Refused::CutOff));
    }

    /// What a file might hold: runs of small numbers, numbers all over a
    /// range, large ones an adaptive context never counts, plain ones between
    /// them, and enough of each that contexts fill and are halved.
    #[derive(Clone, Copy, Debug)]
    enum Written {
        Byte(u8),
        Plain(u32),
        Under(u32, u32),
        Small(usize, u8),
        Middle(usize, u16),
        Large(usize, u32),
    }

    fn written(noise: &mut Noise) -> Written {
        // A static context has a different range nearly every time, the
        // widest compressed one and the narrowest among them.
        let ranges = [1, 2, 3, 7, 100, 255, 256, 257, 5000, 0x3FFE, 0x3FFF, 70_000];
        match noise.under(12) {
            0 => Written::Byte(noise.next() as u8),
            1 => Written::Plain(noise.next()),
            2..=4 => {
                let range = ranges[noise.under(12) as usize];
                Written::Under(range, noise.under(range))
            }
            5 | 6 => Written::Small(0, noise.under(3) as u8),
            7 => Written::Small(1, noise.next() as u8),
            8 => Written::Middle(2, noise.under(700) as u16),
            9 => Written::Middle(3, [0xFFFE, 0xFFFF, 0xFFFD][noise.under(3) as usize]),
            10 => {
                let wide = noise.under(17);
                Written::Large(4, noise.next() >> (14 + wide))
            }
            _ => {
                let rare = [0xFFFF_FFFF, 0xFFFE, 0xFFFD, 0x1_0000, 0, 1];
                Written::Large(5, rare[noise.under(6) as usize])
            }
        }
    }

    #[test]
    fn what_the_published_coder_writes_is_read_back() {
        for plain in [false, true] {
            let mut noise = Noise(0x3D);
            let numbers: Vec<Written> = (0..60_000).map(|_| written(&mut noise)).collect();
            let mut writer = Writer::new(plain);
            for number in &numbers {
                match *number {
                    Written::Byte(value) => writer.u8(value),
                    Written::Plain(value) => writer.u32(value),
                    Written::Under(count, value) => writer.under(count, value),
                    Written::Small(at, value) => writer.adaptive_u8(Context(at), value),
                    Written::Middle(at, value) => writer.adaptive_u16(Context(at), value),
                    Written::Large(at, value) => writer.adaptive_u32(Context(at), value),
                };
            }
            let data = writer.finish();

            let mut budget = Budget::new();
            let mut bits = Bits::new(&data, plain, &mut budget);
            for (at, number) in numbers.iter().enumerate() {
                let (read, stated) = match *number {
                    Written::Byte(value) => (bits.u8().map(u32::from), u32::from(value)),
                    Written::Plain(value) => (bits.u32(), value),
                    Written::Under(count, value) => (bits.under(count), value),
                    Written::Small(at, value) => (
                        bits.adaptive_u8(Context(at)).map(u32::from),
                        u32::from(value),
                    ),
                    Written::Middle(at, value) => (
                        bits.adaptive_u16(Context(at)).map(u32::from),
                        u32::from(value),
                    ),
                    Written::Large(at, value) => (bits.adaptive_u32(Context(at)), value),
                };
                assert_eq!(read, Ok(stated), "number {at}, {number:?}, plain {plain}");
            }
            // The nought that ends the block, and then nothing.
            assert_eq!(bits.u32(), Ok(0));
            assert_eq!(bits.u32(), Err(Refused::CutOff));
        }
    }

    /// The trees of sums give what a list gives, through every halving.
    #[test]
    fn a_context_counts_as_a_list_would() {
        let mut noise = Noise(7);
        let mut histogram = Histogram::default();
        let mut list = vec![0u32; 0x1_0000];
        list[0] = 1;
        let mut total = 1;
        for round in 0..30_000 {
            let symbol = match noise.under(4) {
                0 => noise.under(5),
                1 => 250 + noise.under(12),
                2 => noise.under(0x1_0000),
                _ => 0xFFFE + noise.under(3),
            };
            histogram.add(symbol);
            if symbol < 0xFFFF {
                if total >= 0x1FFF {
                    list.iter_mut().for_each(|count| *count /= 2);
                    list[0] += 1;
                    total = list.iter().sum();
                }
                list[symbol as usize] += 1;
                total += 1;
            }
            if round % 97 != 0 {
                continue;
            }
            assert_eq!(histogram.total, total);
            let place = noise.under(total);
            let mut below = 0;
            let symbol = list
                .iter()
                .position(|count| {
                    below += count;
                    below > place
                })
                .unwrap();
            let count = list[symbol];
            let found = Found {
                symbol: symbol as u32,
                below: below - count,
                count,
            };
            assert_eq!(histogram.find(place), found, "round {round}");
        }
    }

    #[test]
    fn a_place_in_a_list_is_a_place_in_it() {
        let mut budget = Budget::new();
        // No number is under nought, compressed or plain.
        for plain in [false, true] {
            let mut bits = Bits::new(&[0; 8], plain, &mut budget);
            assert_eq!(bits.under(0), Err(Refused::Broken));
        }
        // A plain one is held to its list too.
        let data = 9u32.to_le_bytes();
        assert_eq!(Bits::new(&data, true, &mut budget).under(10), Ok(9));
        assert_eq!(
            Bits::new(&data, true, &mut budget).under(9),
            Err(Refused::Broken)
        );
    }

    #[test]
    fn numbers_that_take_no_bits_take_steps() {
        // The only number under one takes no room in the data.
        let mut budget = Budget::of(0, 1000);
        let mut bits = Bits::new(&[], false, &mut budget);
        for _ in 0..1000 {
            assert_eq!(bits.under(1), Ok(0));
        }
        assert_eq!(bits.under(1), Err(Refused::TooLong));
        assert_eq!(bits.adaptive_u32(Context(0)), Err(Refused::TooLong));
    }

    /// Whatever the data is, it is read as something or refused, and what is
    /// under a count is.
    #[test]
    fn noise_is_read_as_something() {
        let mut noise = Noise(11);
        for round in 0..400 {
            // Runs of one bit bring the coder's ends together on the middle.
            let of = [0xFF, 0x0F, 0x80, 0x01][round % 4];
            let data: Vec<u8> = (0..200)
                .map(|at| match round % 3 {
                    0 => noise.next() as u8,
                    1 if at % 7 > 0 => of,
                    _ => noise.next() as u8 & of,
                })
                .collect();
            let mut budget = Budget::of(0, 5000);
            let mut bits = Bits::new(&data, false, &mut budget);
            let mut read = 0;
            let refused = loop {
                let one = match noise.under(4) {
                    0 => bits.u8().map(u32::from),
                    1 => bits.adaptive_u32(Context(0)),
                    2 => bits.adaptive_u8(Context(1)).map(u32::from),
                    _ => {
                        let count = 1 + noise.under(0x3FFE);
                        bits.under(count).inspect(|value| assert!(*value < count))
                    }
                };
                match one {
                    Ok(_) => read += 1,
                    Err(refused) => break refused,
                }
            };
            assert_eq!(refused, Refused::CutOff, "after {read} numbers");
            assert!(read >= 50, "{read} numbers of two hundred bytes");
        }
    }
}
