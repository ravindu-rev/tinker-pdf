//! What the tests write files with: the writer ECMA-363 defines beside its
//! reader, and the blocks of a file laid out as its tables have them.

use std::collections::BTreeMap;

use crate::bits::Context;

/// The writer clause 10.4 defines, as it is worded and with its counts one
/// by one, so that what reads it back is held to the text and not to
/// itself.
#[derive(Debug)]
pub(crate) struct Writer {
    bytes: Vec<u8>,
    bits: usize,
    low: u32,
    high: u32,
    underflow: u32,
    /// How often each context met each symbol, by the symbol.
    histograms: BTreeMap<usize, BTreeMap<u32, u32>>,
    /// Whether every number is written plainly.
    plain: bool,
}

impl Default for Writer {
    fn default() -> Writer {
        Writer {
            bytes: Vec::new(),
            bits: 0,
            low: 0,
            high: 0xFFFF,
            underflow: 0,
            histograms: BTreeMap::new(),
            plain: false,
        }
    }
}

impl Writer {
    /// A writer of a file that compresses nothing, or of one that does.
    pub(crate) fn new(plain: bool) -> Writer {
        Writer {
            plain,
            ..Writer::default()
        }
    }

    fn bit(&mut self, bit: u32) {
        if self.bits % 8 == 0 {
            self.bytes.push(0);
        }
        *self.bytes.last_mut().unwrap() |= (bit as u8) << (self.bits % 8);
        self.bits += 1;
    }

    /// 10.4.4.2, 10.4.4.4 and 10.4.4.5.
    fn symbol(&mut self, below: u32, frequency: u32, total: u32) {
        let range = self.high - self.low + 1;
        self.high = self.low + range * (below + frequency) / total - 1;
        self.low += range * below / total;
        while self.high & 0x8000 == self.low & 0x8000 {
            let out = self.high >> 15;
            self.bit(out);
            self.high = (self.high & 0x7FFF) << 1 | 1;
            self.low = (self.low & 0x7FFF) << 1;
            while self.underflow > 0 {
                self.bit(1 - out);
                self.underflow -= 1;
            }
        }
        while self.low & 0x4000 != 0 && self.high & 0x4000 == 0 {
            self.high = (self.high & 0x7FFF) << 1 | 1 | 0x8000;
            self.low = (self.low & 0x7FFF) << 1 & 0x7FFF;
            self.underflow += 1;
        }
    }

    /// 10.4.8: a byte in the static context of 256, its bits reversed.
    pub(crate) fn u8(&mut self, value: u8) -> &mut Writer {
        self.symbol(u32::from(value.reverse_bits()), 1, 256);
        self
    }

    pub(crate) fn u16(&mut self, value: u16) -> &mut Writer {
        let [low, high] = value.to_le_bytes();
        self.u8(low).u8(high)
    }

    pub(crate) fn u32(&mut self, value: u32) -> &mut Writer {
        self.u16(value as u16).u16((value >> 16) as u16)
    }

    pub(crate) fn f32(&mut self, value: f32) -> &mut Writer {
        self.u32(value.to_bits())
    }

    pub(crate) fn floats(&mut self, values: &[f32]) -> &mut Writer {
        for value in values {
            self.f32(*value);
        }
        self
    }

    pub(crate) fn string(&mut self, text: &str) -> &mut Writer {
        self.u16(text.len() as u16);
        for byte in text.bytes() {
            self.u8(byte);
        }
        self
    }

    /// A number under `count` in a static context (10.4.5).
    pub(crate) fn under(&mut self, count: u32, value: u32) -> &mut Writer {
        if self.plain || count > 0x3FFE {
            return self.u32(value);
        }
        self.symbol(value, 1, count);
        self
    }

    /// Writes a number an adaptive context has met, and says whether it
    /// had: the escape goes out where it had not.
    fn dynamic(&mut self, context: usize, value: u32) -> bool {
        let histogram = self.histogram(context);
        let mut symbol = value.wrapping_add(1);
        if !histogram.contains_key(&symbol) {
            symbol = 0;
        }
        let below = histogram.range(..symbol).map(|(_, frequency)| frequency);
        let below = below.sum();
        let frequency = histogram[&symbol];
        let total = histogram.values().sum();
        self.symbol(below, frequency, total);
        self.count(context, symbol);
        symbol != 0
    }

    /// 10.4.4.3, with the limits of Annex A's context manager.
    fn count(&mut self, context: usize, symbol: u32) {
        let histogram = self.histogram(context);
        if symbol >= 0xFFFF {
            return;
        }
        if histogram.values().sum::<u32>() >= 0x1FFF {
            for frequency in histogram.values_mut() {
                *frequency >>= 1;
            }
            *histogram.entry(0).or_default() += 1;
            histogram.retain(|_, frequency| *frequency > 0);
        }
        *histogram.entry(symbol).or_default() += 1;
    }

    /// 10.4.3: a context begins with its escape met once.
    fn histogram(&mut self, context: usize) -> &mut BTreeMap<u32, u32> {
        self.histograms
            .entry(context)
            .or_insert_with(|| BTreeMap::from([(0, 1)]))
    }

    pub(crate) fn adaptive_u8(&mut self, context: Context, value: u8) -> &mut Writer {
        if self.plain {
            return self.u8(value);
        }
        if !self.dynamic(context.0, u32::from(value)) {
            self.u8(value);
            self.count(context.0, u32::from(value) + 1);
        }
        self
    }

    pub(crate) fn adaptive_u16(&mut self, context: Context, value: u16) -> &mut Writer {
        if self.plain {
            return self.u16(value);
        }
        if !self.dynamic(context.0, u32::from(value)) {
            self.u16(value);
            self.count(context.0, u32::from(value) + 1);
        }
        self
    }

    pub(crate) fn adaptive_u32(&mut self, context: Context, value: u32) -> &mut Writer {
        if self.plain {
            return self.u32(value);
        }
        if !self.dynamic(context.0, value) {
            self.u32(value);
            self.count(context.0, value.wrapping_add(1));
        }
        self
    }

    /// The data of a block of plain numbers.
    pub(crate) fn data(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }

    /// The data of a block that holds a compressed number: it ends with a
    /// nought of thirty-two bits, which brings out what the coder still
    /// holds of the last one.
    pub(crate) fn finish(&mut self) -> Vec<u8> {
        self.u32(0).data()
    }
}

/// Numbers that look like nothing in particular, the same on every run.
pub(crate) struct Noise(pub(crate) u64);

impl Noise {
    pub(crate) fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    pub(crate) fn under(&mut self, count: u32) -> u32 {
        self.next() % count
    }
}

/// A block's data, written field by field as clause 9's tables have them.
pub(crate) fn data(write: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::default();
    write(&mut writer);
    writer.data()
}

/// A block (9.2): its kind, its two sizes, its data and its metadata, each
/// padded to four bytes.
pub(crate) fn block_with(kind: u32, data: &[u8], metadata: &[u8]) -> Vec<u8> {
    let mut block = Vec::new();
    for word in [kind, data.len() as u32, metadata.len() as u32] {
        block.extend(word.to_le_bytes());
    }
    for part in [data, metadata] {
        block.extend(part);
        block.resize(block.len().next_multiple_of(4), 0);
    }
    block
}

pub(crate) fn block(kind: u32, write: impl FnOnce(&mut Writer)) -> Vec<u8> {
    block_with(kind, &data(write), &[])
}

/// A file of these blocks, whose header states `profile` and its own sizes.
pub(crate) fn file(profile: u32, blocks: &[Vec<u8>]) -> Vec<u8> {
    let size = 12 + 24 + blocks.iter().map(Vec::len).sum::<usize>();
    let mut file = block(0x0044_3355, |out| {
        out.u16(0).u16(3).u32(profile);
        // The size of the declarations, that of the file, and UTF-8.
        out.u32(size as u32).u32(size as u32).u32(0).u32(106);
    });
    file.extend(blocks.iter().flatten());
    file
}

/// A chain (9.4.3) of these blocks.
pub(crate) fn chain(
    called: &str,
    of: u32,
    bounds: impl FnOnce(&mut Writer),
    inner: &[Vec<u8>],
) -> Vec<u8> {
    let mut data = data(|out| {
        out.string(called).u32(of);
        bounds(out);
    });
    data.resize(data.len().next_multiple_of(4), 0);
    data.extend((inner.len() as u32).to_le_bytes());
    data.extend(inner.iter().flatten());
    block_with(0xFFFF_FF14, &data, &[])
}
