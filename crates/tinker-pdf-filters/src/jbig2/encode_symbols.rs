//! Symbol-coded JBIG2, without loss: the writer's half of
//! [`super::symbol_dictionary`] and [`super::text_region`] (ITU-T T.88 6.5 and
//! 6.4). `docs/design/jbig2-symbol-text.md`, "The symbol encoder", has the
//! design, and what adjudicates it: `tests/jbig2_annex_h.rs` codes what Annex
//! H.1's segments decode to back to their bytes.
//!
//! A symbol is the shape of an 8-connected component of a page's black pixels,
//! and [`Components`] finds them: two components of one size with the same
//! pixels are one [`Shape`]. A component's box may hold other ink, so a shape
//! is its component's own pixels and no others; components share no pixel, so
//! every shape drawn where its components stand is the page again.

use super::encode::{adaptive, decisions, pack, write_adaptive_pixels};
use super::{
    iaid_contexts, symbol_code_length, template_bits, Bitmap, Jbig2EncodeError, Jbig2Raster,
    RegionInfo, INT_CONTEXTS,
};
use crate::mq::encoder::MqEncoder;

/// A symbol dictionary to be coded: its symbols, and what 7.4.2.1 says of how.
#[derive(Clone, Copy, Debug)]
pub struct Jbig2SymbolDictionarySource<'a> {
    /// 7.4.2.1.1's SDTEMPLATE, 0 to 3, which every symbol is coded at.
    pub template: u8,
    /// 7.4.2.1.2's AT pixels, as [`crate::Jbig2GenericSource::at`].
    pub at: [(i8, i8); 4],
    /// The symbols, in the order the dictionary numbers and exports them.
    /// Neighbours of one height are one of 6.5.5's height classes, so a list
    /// sorted by height codes in the fewest.
    pub symbols: &'a [Jbig2Raster<'a>],
}

/// The **data** of a symbol dictionary segment (T.88 7.4.2) holding `source`'s
/// symbols: 7.4.2.1's flags, AT pixels and counts, then 6.5.5's procedure with
/// SDHUFF and SDREFAGG 0. It imports no symbol, exports every one it has, and
/// takes no context from another dictionary and leaves none to one.
///
/// What 7.2's segment header wraps, as [`crate::jbig2_generic_region_segment`]
/// gives a region's.
///
/// # Errors
/// Any [`Jbig2EncodeError`]: a symbol that is not a bitmap, a template or an
/// adaptive pixel there is not, or more symbols than the segment can count.
pub fn symbol_dictionary_segment(
    source: &Jbig2SymbolDictionarySource<'_>,
) -> Result<Vec<u8>, Jbig2EncodeError> {
    let symbols = source
        .symbols
        .iter()
        .map(pack)
        .collect::<Result<Vec<Bitmap>, _>>()?;
    dictionary_data(&symbols, source.template, &source.at)
}

/// [`symbol_dictionary_segment`], over symbols already packed.
fn dictionary_data(
    symbols: &[Bitmap],
    template: u8,
    at: &[(i8, i8); 4],
) -> Result<Vec<u8>, Jbig2EncodeError> {
    let reads = adaptive(template, at)?;
    let count = i32::try_from(symbols.len()).map_err(|_| Jbig2EncodeError::TooMany {
        count: symbols.len(),
    })?;

    // One coder and every procedure's contexts end to end in its array: the
    // symbols' generic regions share theirs across the whole dictionary
    // (6.5.8.1), and IADH, IADW and IAEX have their own.
    let delta_height = 1 << template_bits(template);
    let delta_width = delta_height + INT_CONTEXTS;
    let export = delta_width + INT_CONTEXTS;
    let mut coder = MqEncoder::new(export + INT_CONTEXTS);
    let mut height = 0;
    for class in symbols.chunk_by(|a, b| a.height == b.height) {
        // `pack` bounds both sides to an `i32`, so no difference overflows one.
        let tall = class[0].height as i32;
        integer(&mut coder, delta_height, Some(tall - height));
        height = tall;
        let mut width = 0;
        for symbol in class {
            let wide = symbol.width as i32;
            integer(&mut coder, delta_width, Some(wide - width));
            width = wide;
            decisions(symbol, template, false, &reads, |context, pixel| {
                coder.encode_at(context, pixel);
            });
        }
        integer(&mut coder, delta_width, None);
    }
    // 6.5.10's runs, the first of symbols not exported: there are none, and
    // the next is every symbol there is.
    integer(&mut coder, export, Some(0));
    if count > 0 {
        integer(&mut coder, export, Some(count));
    }
    let coded = coder.flush();

    let mut out = Vec::with_capacity(coded.len() + 18);
    // 7.4.2.1.1: bits 10 and 11 are SDTEMPLATE, and every other bit is 0.
    out.extend_from_slice(&(u16::from(template) << 10).to_be_bytes());
    write_adaptive_pixels(&mut out, template, at);
    // SDNUMEXSYMS and SDNUMNEWSYMS.
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&coded);
    Ok(out)
}

/// A symbol where a text region draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jbig2Instance {
    /// The symbol's number in [`Jbig2TextRegionSource::symbols`].
    pub symbol: u32,
    /// Where its upper left corner goes, from the region's own. What of it is
    /// outside the region is not drawn.
    pub x: i32,
    pub y: i32,
}

/// A text region to be coded: the instances drawn in it, and what 7.4.3.1 says
/// of how.
#[derive(Clone, Copy, Debug)]
pub struct Jbig2TextRegionSource<'a> {
    pub width: u32,
    pub height: u32,
    /// The width and the height of every symbol the dictionaries the segment
    /// refers to export, in the order it refers to them and they export them,
    /// which is what numbers them. How many there are decides how many bits
    /// each number takes.
    pub symbols: &'a [(u32, u32)],
    /// In any order: 6.4.5 codes them strip by strip and along each, and drawn
    /// by OR they are one picture in every order.
    pub instances: &'a [Jbig2Instance],
    /// 7.4.3.1.1's SBSTRIPS, 1, 2, 4 or 8: how many rows a strip has.
    /// Instances whose last rows are in one strip are coded together.
    pub strip_rows: u8,
    /// 7.4.3.1.1's SBDSOFFSET, -16 to 15: what every gap between an instance
    /// and the one before it in its strip is coded less.
    pub offset: i8,
    /// How many strips above the region the coordinate the strips are counted
    /// from starts, which is 6.4.5's initial STRIPT.
    pub strips_above: u16,
}

/// The **data** of a text region segment (T.88 7.4.3) drawing `source`'s
/// instances: 7.4.1's region field, 7.4.3.1's flags and count, then 6.4.5's
/// procedure with SBHUFF and SBREFINE 0, each instance placed by its bottom
/// left corner and drawn by OR on white.
///
/// `x`, `y` and `op` are the region's own placement, as
/// [`crate::jbig2_generic_region_segment`] has them, and the segment header is
/// the caller's as it is there: it has to refer to the dictionaries
/// [`Jbig2TextRegionSource::symbols`] lists.
///
/// # Errors
/// Any [`Jbig2EncodeError`]: a region of no size, a strip or an offset the
/// flags cannot say, an instance of a symbol there is not, or one placed out of
/// a coordinate's reach.
pub fn text_region_segment(
    source: &Jbig2TextRegionSource<'_>,
    x: u32,
    y: u32,
    op: u8,
) -> Result<Vec<u8>, Jbig2EncodeError> {
    let (width, height) = (source.width, source.height);
    if [width, height]
        .iter()
        .any(|&side| side == 0 || i32::try_from(side).is_err())
    {
        return Err(Jbig2EncodeError::BadDimensions { width, height });
    }
    if !matches!(source.strip_rows, 1 | 2 | 4 | 8) {
        return Err(Jbig2EncodeError::BadStrip(source.strip_rows));
    }
    if !(-16..=15).contains(&source.offset) {
        return Err(Jbig2EncodeError::BadOffset(source.offset));
    }
    let count = source.instances.len();
    let count = u32::try_from(count).map_err(|_| Jbig2EncodeError::TooMany { count })?;
    let placed = placed(source.symbols, source.instances, source.strip_rows)?;
    let coded = code_instances(source, &placed)?;

    let mut out = Vec::with_capacity(coded.len() + 23);
    RegionInfo {
        width,
        height,
        x,
        y,
        op,
        coloured: false,
    }
    .write(&mut out);
    // 7.4.3.1.1: the strip's logarithm in bits 2 and 3, SBDSOFFSET in 10 to
    // 14, and 0 for the rest, which is BOTTOMLEFT, not transposed, OR, and
    // white.
    let flags =
        ((source.strip_rows.trailing_zeros() as u16) << 2) | ((source.offset as u16 & 0x1F) << 10);
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&coded);
    Ok(out)
}

/// An instance as 6.4.5 has it, by its bottom left corner.
struct Placed<'a> {
    instance: &'a Jbig2Instance,
    /// The strip the corner's row is in, and which of the strip's it is.
    strip: i64,
    row: i64,
    /// The instance's last column, where it leaves CURS.
    end: i64,
}

impl Placed<'_> {
    /// `value`, a coordinate of this instance's or its distance from another,
    /// as T.88 holds one.
    fn coordinate(&self, value: i64) -> Result<i32, Jbig2EncodeError> {
        i32::try_from(value).map_err(|_| Jbig2EncodeError::BadPlacement {
            x: self.instance.x,
            y: self.instance.y,
        })
    }
}

/// `instances` in the order 6.4.5 codes them: by strip, then by S, and those
/// that stand at one place as they were given.
fn placed<'a>(
    symbols: &[(u32, u32)],
    instances: &'a [Jbig2Instance],
    strip_rows: u8,
) -> Result<Vec<Placed<'a>>, Jbig2EncodeError> {
    let rows = i64::from(strip_rows);
    let mut out = Vec::with_capacity(instances.len());
    for instance in instances {
        let &(width, height) =
            symbols
                .get(instance.symbol as usize)
                .ok_or(Jbig2EncodeError::NoSymbol {
                    symbol: instance.symbol,
                    symbols: symbols.len(),
                })?;
        let bottom = i64::from(instance.y) + i64::from(height) - 1;
        let placed = Placed {
            instance,
            strip: bottom.div_euclid(rows),
            row: bottom.rem_euclid(rows),
            end: i64::from(instance.x) + i64::from(width) - 1,
        };
        for coordinate in [bottom, placed.strip * rows, placed.end] {
            placed.coordinate(coordinate)?;
        }
        out.push(placed);
    }
    out.sort_by_key(|placed| (placed.strip, placed.instance.x));
    Ok(out)
}

/// 6.4.5, coding: `placed`, under `source`'s strip, offset and start.
fn code_instances(
    source: &Jbig2TextRegionSource<'_>,
    placed: &[Placed<'_>],
) -> Result<Vec<u8>, Jbig2EncodeError> {
    // One coder, and the contexts of IADT, IAFS, IADS, IAIT and IAID in turn.
    let id_length = symbol_code_length(source.symbols.len());
    let delta_t = 0;
    let first_s = delta_t + INT_CONTEXTS;
    let delta_s = first_s + INT_CONTEXTS;
    let in_strip = delta_s + INT_CONTEXTS;
    let id = in_strip + INT_CONTEXTS;
    let mut coder = MqEncoder::new(id + iaid_contexts(id_length));

    integer(&mut coder, delta_t, Some(i32::from(source.strips_above)));
    let mut strip = -i64::from(source.strips_above);
    let mut first = 0;
    for line in placed.chunk_by(|a, b| a.strip == b.strip) {
        let above = line[0].coordinate(line[0].strip - strip)?;
        integer(&mut coder, delta_t, Some(above));
        strip = line[0].strip;
        // A strip's first instance is coded from the first of the strip
        // before, and each other from the last column of the one before it.
        let mut end = None;
        for at in line {
            let s = i64::from(at.instance.x);
            match end {
                None => {
                    integer(&mut coder, first_s, Some(at.coordinate(s - first)?));
                    first = s;
                }
                Some(end) => {
                    let gap = at.coordinate(s - end - i64::from(source.offset))?;
                    integer(&mut coder, delta_s, Some(gap));
                }
            }
            if source.strip_rows > 1 {
                integer(&mut coder, in_strip, Some(at.row as i32));
            }
            symbol_id(&mut coder, id, id_length, at.instance.symbol);
            end = Some(at.end);
        }
        integer(&mut coder, delta_s, None);
    }
    Ok(coder.flush())
}

/// A.3, coding: a symbol's number in `length` bits, each in the context of
/// those before it, from `base` on, for [`super::decode_iaid`] to read.
fn symbol_id(coder: &mut MqEncoder, base: usize, length: u32, number: u32) {
    let mut prev = 1;
    for at in (0..length).rev() {
        let bit = (number >> at) & 1;
        coder.encode_at(base + prev, bit as u8);
        prev = (prev << 1) | bit as usize;
    }
}

/// Table A.1: the width of each field a magnitude is coded in, and the
/// magnitude it starts from. A magnitude goes in the last that reaches down to
/// it.
const RANGES: [(u32, i64); 6] = [(2, 0), (4, 4), (6, 20), (8, 84), (12, 340), (32, 4436)];

/// A.2, coding: `value`, or OOB for `None`, in the [`INT_CONTEXTS`] contexts
/// from `base` on, for [`super::decode_int`] to read.
fn integer(coder: &mut MqEncoder, base: usize, value: Option<i32>) {
    // PREV: the bits coded so far, folded back at nine as the decoder folds
    // them.
    let mut prev = 1;
    let mut code = |bit: bool| {
        coder.encode_at(base + prev, u8::from(bit));
        prev = (prev << 1) | usize::from(bit);
        if prev >= 512 {
            prev = (prev & 511) | 256;
        }
    };
    // OOB is the zero that is negative.
    let magnitude = value.map_or(0, |value| i64::from(value).abs());
    code(value.is_none_or(|value| value < 0));
    let range = RANGES
        .iter()
        .rposition(|&(_, from)| magnitude >= from)
        .unwrap_or(0);
    for _ in 0..range {
        code(true);
    }
    if range + 1 < RANGES.len() {
        code(false);
    }
    let (width, from) = RANGES[range];
    for bit in (0..width).rev() {
        code(((magnitude - from) >> bit) & 1 == 1);
    }
}

/// Black pixels side by side: columns `start..end` of row `y`. Runs compare
/// in raster order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    y: u32,
    start: u32,
    end: u32,
}

/// An 8-connected component: its box, and where its runs are.
#[derive(Clone, Copy, Debug)]
struct Component {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// Its first run in [`Components::runs`], and how many follow with it.
    first: usize,
    count: usize,
}

/// The 8-connected components of a bitmap's black pixels, in the raster order
/// of their first ones.
struct Components {
    components: Vec<Component>,
    /// Every component's runs, one component after another, each in raster
    /// order and measured from the corner of its component's box.
    runs: Vec<Run>,
    /// The components ordered by height, then width, then runs, those of one
    /// shape in raster order.
    by_shape: Vec<usize>,
}

impl Components {
    /// Finds them, or `None` where `bitmap` has more than `most` runs.
    ///
    /// A component is found by joining the runs that touch. Under
    /// 8-connection a run touches one in the row above that it overlaps or
    /// meets at a corner, so what is held is the bitmap's runs and never a
    /// label a pixel.
    fn find(bitmap: &Bitmap, most: usize) -> Option<Components> {
        let mut runs = Vec::new();
        let mut rows = Vec::with_capacity(bitmap.height as usize);
        for y in 0..bitmap.height {
            let first = runs.len();
            row_runs(bitmap, y, &mut runs);
            if runs.len() > most {
                return None;
            }
            rows.push(first..runs.len());
        }

        let mut joined = Joined::new(runs.len());
        for pair in rows.windows(2) {
            let (mut above, mut here) = (pair[0].start, pair[1].start);
            while above < pair[0].end && here < pair[1].end {
                let (a, b) = (runs[above], runs[here]);
                if a.start <= b.end && b.start <= a.end {
                    joined.join(above, here);
                }
                // The one that ends first can touch nothing further on.
                if a.end < b.end {
                    above += 1;
                } else {
                    here += 1;
                }
            }
        }

        // A component's root is its first run, so roots come in the order the
        // components are numbered in, each before the runs joined to it.
        let mut components: Vec<Component> = Vec::new();
        let mut owners = Vec::with_capacity(runs.len());
        for (index, run) in runs.iter().enumerate() {
            let root = joined.root(index);
            let owner = if root == index {
                components.push(Component {
                    x: run.start,
                    y: run.y,
                    width: 0,
                    height: 0,
                    first: 0,
                    count: 0,
                });
                components.len() - 1
            } else {
                owners[root]
            };
            owners.push(owner);
            let component = &mut components[owner];
            let right = run.end.max(component.x + component.width);
            component.x = run.start.min(component.x);
            component.width = right - component.x;
            component.height = run.y + 1 - component.y;
            component.count += 1;
        }

        // Each component's runs side by side, in raster order still.
        let mut next = 0;
        for component in &mut components {
            component.first = next;
            next += component.count;
            component.count = 0;
        }
        let mut grouped = runs.clone();
        for (run, &owner) in runs.iter().zip(&owners) {
            let component = &mut components[owner];
            grouped[component.first + component.count] = Run {
                y: run.y - component.y,
                start: run.start - component.x,
                end: run.end - component.x,
            };
            component.count += 1;
        }

        let mut found = Components {
            by_shape: (0..components.len()).collect(),
            components,
            runs: grouped,
        };
        let mut by_shape = std::mem::take(&mut found.by_shape);
        by_shape.sort_by(|&a, &b| found.shape_of(a).cmp(&found.shape_of(b)));
        found.by_shape = by_shape;
        Some(found)
    }

    /// What two components must share to be one shape: a height, a width and
    /// every run.
    fn shape_of(&self, component: usize) -> (u32, u32, &[Run]) {
        let c = &self.components[component];
        (c.height, c.width, &self.runs[c.first..c.first + c.count])
    }

    /// The shapes, by height, then width, then runs.
    fn shapes(&self) -> impl Iterator<Item = Shape<'_>> {
        self.by_shape
            .chunk_by(|&a, &b| self.shape_of(a) == self.shape_of(b))
            .map(|uses| {
                let (height, width, runs) = self.shape_of(uses[0]);
                Shape {
                    width,
                    height,
                    runs,
                    uses,
                }
            })
    }
}

/// The components of a page that are one size with the same pixels, which is
/// what a symbol is.
#[derive(Clone, Copy, Debug)]
struct Shape<'a> {
    width: u32,
    height: u32,
    runs: &'a [Run],
    /// The components, as [`Components::components`] numbers them, in raster
    /// order.
    uses: &'a [usize],
}

impl Shape<'_> {
    /// The shape on a bitmap of its own size.
    fn bitmap(&self) -> Option<Bitmap> {
        let mut bitmap = Bitmap::new(self.width, self.height, usize::MAX)?;
        for run in self.runs {
            blacken(&mut bitmap, run);
        }
        Some(bitmap)
    }
}

/// Which runs are one component: a forest in which each component's earliest
/// run is its root.
struct Joined {
    /// Each run's parent, a root its own.
    parents: Vec<usize>,
}

impl Joined {
    fn new(runs: usize) -> Joined {
        Joined {
            parents: (0..runs).collect(),
        }
    }

    fn root(&mut self, mut run: usize) -> usize {
        while self.parents[run] != run {
            // Halves the path for whoever asks next.
            self.parents[run] = self.parents[self.parents[run]];
            run = self.parents[run];
        }
        run
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.parents[a.max(b)] = a.min(b);
    }
}

/// Appends row `y`'s runs, left to right.
fn row_runs(bitmap: &Bitmap, y: u32, runs: &mut Vec<Run>) {
    let from = y as usize * bitmap.stride;
    let row = bitmap
        .bits
        .get(from..from + bitmap.stride)
        .unwrap_or_default();
    // A bit where a pixel differs from the one to its left is where a run
    // starts, or where the one that is open ends.
    let mut left = 0u8;
    let mut open = None;
    for (index, &byte) in row.iter().enumerate() {
        let mut edges = byte ^ ((byte >> 1) | (left << 7));
        left = byte & 1;
        while edges != 0 {
            let bit = edges.leading_zeros();
            edges &= !(0x80 >> bit);
            let x = index as u32 * 8 + bit;
            match open.take() {
                Some(start) => runs.push(Run { y, start, end: x }),
                None => open = Some(x),
            }
        }
    }
    if let Some(start) = open {
        runs.push(Run {
            y,
            start,
            end: bitmap.width,
        });
    }
}

/// Blackens `run`'s pixels.
fn blacken(bitmap: &mut Bitmap, run: &Run) {
    let row = run.y as usize * bitmap.stride;
    let (start, end) = (run.start as usize, run.end as usize);
    for index in start / 8..end.div_ceil(8) {
        // The run's part of the byte's eight pixels, the leftmost in bit 7.
        let from = start.saturating_sub(index * 8);
        let to = (end - index * 8).min(8);
        let mask = (0xFF >> from) & !(0xFFu32 >> to);
        if let Some(byte) = bitmap.bits.get_mut(row + index) {
            *byte |= mask as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dictionary_segment, test_page};
    use super::super::{
        composite_signed, kind, symbol_dictionary, text_region, Jbig2Refusal, Segment, Work,
        NOMINAL_AT,
    };
    use super::*;
    use std::collections::BTreeMap;

    fn drawn(width: u32, height: u32, black: impl Fn(u32, u32) -> bool) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("a test bitmap");
        for y in 0..height {
            for x in 0..width {
                bitmap.set(x, y, u32::from(black(x, y)));
            }
        }
        bitmap
    }

    /// About one pixel in `one_in` black, by a hash of where it is.
    fn speckled(width: u32, height: u32, one_in: u64, seed: u64) -> Bitmap {
        drawn(width, height, |x, y| {
            let mut hash = ((u64::from(y) << 32) | u64::from(x)).wrapping_add(seed);
            hash = (hash ^ (hash >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            hash = (hash ^ (hash >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (hash ^ (hash >> 31)) % one_in == 0
        })
    }

    /// Bitmaps whose components meet every way there is: at a corner, only
    /// further down, around one another, across a byte and at every edge, over
    /// widths that end a byte and ones that do not.
    fn specimens() -> Vec<(String, Bitmap)> {
        let mut all = Vec::new();
        for (width, height) in [(1, 1), (1, 9), (7, 5), (8, 5), (9, 5), (31, 17), (64, 40)] {
            for one_in in [1, 2, 3, 5, 12] {
                all.push((
                    format!("one pixel in {one_in}, {width} x {height}"),
                    speckled(width, height, one_in, u64::from(width) * one_in),
                ));
            }
        }
        all.push(("white".into(), drawn(17, 6, |_, _| false)));
        all.push(("hatching".into(), drawn(40, 33, |x, y| (x + y) % 5 == 0)));
        all.push((
            "hatching the other way".into(),
            drawn(40, 33, |x, y| (x + 2 * 33 - y) % 4 == 0),
        ));
        all.push((
            "teeth joined at the foot".into(),
            drawn(33, 12, |x, y| x % 3 == 0 || y == 11),
        ));
        all.push((
            "teeth joined at the head".into(),
            drawn(33, 12, |x, y| x % 3 == 1 || y == 0),
        ));
        all.push((
            "frames in frames".into(),
            drawn(26, 23, |x, y| x.min(y).min(25 - x).min(22 - y) % 2 == 0),
        ));
        all
    }

    fn raster(bitmap: &Bitmap) -> Jbig2Raster<'_> {
        Jbig2Raster {
            width: bitmap.width,
            height: bitmap.height,
            stride: bitmap.stride,
            data: &bitmap.bits,
        }
    }

    fn nominal(template: u8) -> [(i8, i8); 4] {
        NOMINAL_AT[usize::from(template)].map(|(x, y)| (x as i8, y as i8))
    }

    /// The symbols a dictionary's segment data decodes to, and what the
    /// decoder said on the way.
    fn decoded(data: &[u8]) -> (Option<Vec<Bitmap>>, Vec<Jbig2Refusal>) {
        let mut refusals = Vec::new();
        let symbols = symbol_dictionary(
            &dictionary_segment(1, &[], data),
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 24),
            &mut refusals,
        );
        (symbols, refusals)
    }

    /// **A dictionary decodes to its symbols, exactly**, at every template and
    /// with the adaptive pixels at their nominal places and elsewhere: one of
    /// no symbols, one of one, one whose heights and widths go down as well as
    /// up, and one whose steps between them are in each of Table A.1's ranges
    /// that a bitmap can be the size of.
    #[test]
    fn a_generated_dictionary_decodes_to_its_symbols() {
        let sizes: [&[(u32, u32)]; 4] = [
            &[],
            &[(9, 7)],
            &[(5, 9), (3, 9), (12, 9), (8, 4), (8, 4), (1, 30), (17, 11)],
            &[
                (3, 1),
                (12, 1),
                (60, 1),
                (260, 1),
                (900, 1),
                (9_000, 1),
                (2, 1),
                (2, 6_000),
            ],
        ];
        for sizes in sizes {
            let symbols: Vec<Bitmap> = sizes
                .iter()
                .enumerate()
                .map(|(index, &(width, height))| speckled(width, height, 3, index as u64))
                .collect();
            let rasters: Vec<Jbig2Raster<'_>> = symbols.iter().map(raster).collect();
            for template in 0..4 {
                for at in [
                    nominal(template),
                    [(-5, 0), (4, -1), (-128, -2), (127, -128)],
                ] {
                    let data = symbol_dictionary_segment(&Jbig2SymbolDictionarySource {
                        template,
                        at,
                        symbols: &rasters,
                    })
                    .expect("a dictionary");
                    let (decoded, refusals) = decoded(&data);
                    assert!(
                        decoded.as_ref() == Some(&symbols),
                        "{} symbols at template {template}, {at:?}: {refusals:?}",
                        symbols.len()
                    );
                    assert_eq!(refusals, []);
                }
            }
        }
    }

    /// What a dictionary cannot be is refused, by what is wrong with it.
    #[test]
    fn a_symbol_that_is_not_a_bitmap_is_refused() {
        let good = speckled(9, 4, 2, 0);
        let dictionary = |template, at, symbol: Jbig2Raster<'_>| {
            symbol_dictionary_segment(&Jbig2SymbolDictionarySource {
                template,
                at,
                symbols: &[raster(&good), symbol],
            })
        };
        assert!(dictionary(1, nominal(1), raster(&good)).is_ok());
        assert_eq!(
            dictionary(4, nominal(0), raster(&good)),
            Err(Jbig2EncodeError::BadTemplate(4))
        );
        assert_eq!(
            dictionary(2, [(0, 0); 4], raster(&good)),
            Err(Jbig2EncodeError::BadAdaptivePixel { x: 0, y: 0 })
        );
        assert_eq!(
            dictionary(
                0,
                nominal(0),
                Jbig2Raster {
                    width: 0,
                    ..raster(&good)
                }
            ),
            Err(Jbig2EncodeError::BadDimensions {
                width: 0,
                height: 4
            })
        );
        assert_eq!(
            dictionary(
                0,
                nominal(0),
                Jbig2Raster {
                    stride: 1,
                    ..raster(&good)
                }
            ),
            Err(Jbig2EncodeError::ShortStride {
                stride: 1,
                row_bytes: 2
            })
        );
        assert_eq!(
            dictionary(
                0,
                nominal(0),
                Jbig2Raster {
                    data: &good.bits[1..],
                    ..raster(&good)
                }
            ),
            Err(Jbig2EncodeError::ShortData { have: 7, need: 8 })
        );
    }

    fn size(bitmap: &Bitmap) -> (u32, u32) {
        (bitmap.width, bitmap.height)
    }

    /// `source` coded for a region at (7, 9), and read back as the decoder
    /// reads the segment.
    fn region(source: &Jbig2TextRegionSource<'_>, symbols: &[Bitmap]) -> Bitmap {
        let data = text_region_segment(source, 7, 9, 2).expect("a region");
        let mut refusals = Vec::new();
        let segment = Segment {
            kind: kind::IMMEDIATE_LOSSLESS_TEXT_REGION,
            ..dictionary_segment(2, &[1], &data)
        };
        let read = text_region(
            &segment,
            symbols,
            &[],
            1 << 24,
            &mut Work::new(1 << 24),
            &mut refusals,
        );
        assert_eq!(refusals, []);
        let (info, bitmap) = read.expect("the region decodes");
        assert_eq!((info.x, info.y, info.op), (7, 9, 2));
        bitmap
    }

    /// The instances drawn, with no text region between.
    fn drawing(source: &Jbig2TextRegionSource<'_>, symbols: &[Bitmap]) -> Bitmap {
        let mut bitmap = Bitmap::new(source.width, source.height, 1 << 20).expect("a region");
        for at in source.instances {
            let symbol = &symbols[at.symbol as usize];
            composite_signed(&mut bitmap, symbol, i64::from(at.x), i64::from(at.y), 0);
        }
        bitmap
    }

    /// **A text region decodes to its placements, exactly**: symbols of every
    /// size one to a cell and in disorder, and scattered over one another and
    /// over every edge, for every strip there is, offsets from end to end of
    /// their field, a coordinate that starts at the region or above it, and
    /// numbers of no bits, one, two and five.
    #[test]
    fn a_generated_text_region_decodes_to_its_placements() {
        let mut state = 7u64;
        let mut below = |bound: u32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) % u64::from(bound)) as u32
        };
        for (count, instances) in [(1, 1), (2, 40), (4, 40), (17, 90), (17, 0)] {
            let symbols: Vec<Bitmap> = (0..count)
                .map(|index| speckled(1 + below(9), 1 + below(11), 2, index))
                .collect();
            let sizes: Vec<(u32, u32)> = symbols.iter().map(size).collect();
            let named: Vec<u32> = (0..instances).map(|_| below(count as u32)).collect();
            let apart: Vec<Jbig2Instance> = (0..instances)
                .map(|index| index * 7 % instances.max(1))
                .zip(&named)
                .map(|(cell, &symbol)| Jbig2Instance {
                    symbol,
                    x: cell % 10 * 12,
                    y: cell / 10 * 13,
                })
                .collect();
            let scattered: Vec<Jbig2Instance> = named
                .iter()
                .map(|&symbol| Jbig2Instance {
                    symbol,
                    x: below(150) as i32 - 15,
                    y: below(150) as i32 - 15,
                })
                .collect();
            for instances in [&apart, &scattered] {
                for (strip_rows, offset, strips_above) in
                    [(1, 0, 0), (2, -16, 3), (4, 3, 1), (8, 15, 2), (8, -1, 0)]
                {
                    let source = Jbig2TextRegionSource {
                        width: 121,
                        height: 119,
                        symbols: &sizes,
                        instances,
                        strip_rows,
                        offset,
                        strips_above,
                    };
                    assert_eq!(
                        region(&source, &symbols),
                        drawing(&source, &symbols),
                        "{} of {count} symbols, strips of {strip_rows}, offset {offset}",
                        instances.len()
                    );
                }
            }
        }
    }

    /// Gaps and strips as far apart as each of Table A.1's ranges reaches, both
    /// ways: the first instance of a strip is coded from the first of the one
    /// before, so a page that steps in and out has both signs.
    #[test]
    fn a_text_region_reaches_as_far_as_its_page() {
        let symbols = [speckled(3, 2, 2, 5), speckled(5, 1, 2, 6)];
        let sizes: Vec<(u32, u32)> = symbols.iter().map(size).collect();
        let places = [
            (0, 0),
            (9, 0),
            (40, 0),
            (260, 0),
            (1_200, 0),
            (9_000, 0),
            (8_000, 7),
            (3, 90),
            (12, 500),
            (7_990, 6_000),
        ];
        let instances: Vec<Jbig2Instance> = places
            .iter()
            .enumerate()
            .map(|(index, &(x, y))| Jbig2Instance {
                symbol: index as u32 % 2,
                x,
                y,
            })
            .collect();
        let source = Jbig2TextRegionSource {
            width: 9_010,
            height: 6_100,
            symbols: &sizes,
            instances: &instances,
            strip_rows: 1,
            offset: 0,
            strips_above: 0,
        };
        let data = text_region_segment(&source, 0, 0, 0).expect("a region");
        let segment = dictionary_segment(2, &[1], &data);
        let mut refusals = Vec::new();
        let (_, read) = text_region(
            &segment,
            &symbols,
            &[],
            1 << 24,
            &mut Work::new(1 << 24),
            &mut refusals,
        )
        .expect("the region decodes");
        let mut expected = Bitmap::new(9_010, 6_100, 1 << 24).expect("a page");
        for at in &instances {
            let symbol = &symbols[at.symbol as usize];
            expected.composite(symbol, at.x as u32, at.y as u32, 0);
        }
        assert!(read == expected, "{refusals:?}");
    }

    /// What a text region cannot be is refused, by what is wrong with it.
    #[test]
    fn a_region_that_cannot_be_placed_is_refused() {
        let base = Jbig2TextRegionSource {
            width: 20,
            height: 10,
            symbols: &[(3, 4), (2, 2)],
            instances: &[Jbig2Instance {
                symbol: 1,
                x: 4,
                y: 4,
            }],
            strip_rows: 4,
            offset: 0,
            strips_above: 0,
        };
        let refusal =
            |source: &Jbig2TextRegionSource<'_>| text_region_segment(source, 0, 0, 0).err();
        let at = |symbol, x, y| Jbig2Instance { symbol, x, y };
        assert_eq!(refusal(&base), None);
        for (width, height) in [(0, 10), (20, 0), (1 << 31, 10), (20, 1 << 31)] {
            assert_eq!(
                refusal(&Jbig2TextRegionSource {
                    width,
                    height,
                    ..base
                }),
                Some(Jbig2EncodeError::BadDimensions { width, height })
            );
        }
        for strip_rows in [0, 3, 16] {
            assert_eq!(
                refusal(&Jbig2TextRegionSource { strip_rows, ..base }),
                Some(Jbig2EncodeError::BadStrip(strip_rows))
            );
        }
        for offset in [-17, 16] {
            assert_eq!(
                refusal(&Jbig2TextRegionSource { offset, ..base }),
                Some(Jbig2EncodeError::BadOffset(offset))
            );
        }
        for (instances, error) in [
            (
                &[at(0, 0, 0), at(2, 0, 0)][..],
                Jbig2EncodeError::NoSymbol {
                    symbol: 2,
                    symbols: 2,
                },
            ),
            // The last row, the last column, and a gap past an `i32`.
            (
                &[at(0, 0, i32::MAX)],
                Jbig2EncodeError::BadPlacement { x: 0, y: i32::MAX },
            ),
            (
                &[at(1, i32::MAX, 3)],
                Jbig2EncodeError::BadPlacement { x: i32::MAX, y: 3 },
            ),
            (
                &[at(1, 1_000_000_000, 3), at(1, -2_000_000_000, 3)],
                Jbig2EncodeError::BadPlacement {
                    x: 1_000_000_000,
                    y: 3,
                },
            ),
        ] {
            assert_eq!(
                refusal(&Jbig2TextRegionSource { instances, ..base }),
                Some(error)
            );
        }
    }

    /// The components by another road: a flood from each black pixel no flood
    /// has reached, over its eight neighbours. Each is the pixels it reached,
    /// as rows and columns, in raster order.
    fn flooded(bitmap: &Bitmap) -> Vec<Vec<(u32, u32)>> {
        let (width, height) = (bitmap.width as i32, bitmap.height as i32);
        let mut reached = vec![false; (width * height) as usize];
        let mut components = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let mut waiting = vec![(x, y)];
                let mut component = Vec::new();
                while let Some((x, y)) = waiting.pop() {
                    if bitmap.get(x, y) == 0 || reached[(y * width + x) as usize] {
                        continue;
                    }
                    reached[(y * width + x) as usize] = true;
                    component.push((y as u32, x as u32));
                    for (dy, dx) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dy, dx))) {
                        waiting.push((x + dx, y + dy));
                    }
                }
                if !component.is_empty() {
                    component.sort_unstable();
                    components.push(component);
                }
            }
        }
        components
    }

    /// A flooded component's box: its corner, its width and its height.
    fn box_of(component: &[(u32, u32)]) -> (u32, u32, u32, u32) {
        let left = component.iter().map(|&(_, x)| x).min().expect("a pixel");
        let right = component.iter().map(|&(_, x)| x).max().expect("a pixel");
        let (top, bottom) = (component[0].0, component[component.len() - 1].0);
        (left, top, right - left + 1, bottom - top + 1)
    }

    fn found(bitmap: &Bitmap) -> Components {
        Components::find(bitmap, usize::MAX).expect("no bitmap has more runs than that")
    }

    /// **The components are the ones a flood fill finds**, in the same order,
    /// each with its box and every pixel, and no search is made where there
    /// are more runs than were asked for.
    #[test]
    fn the_components_are_the_ones_a_flood_fill_finds() {
        for (name, bitmap) in specimens() {
            let expected = flooded(&bitmap);
            let components = found(&bitmap);
            assert_eq!(components.components.len(), expected.len(), "{name}");
            for (component, pixels) in components.components.iter().zip(&expected) {
                assert_eq!(
                    (component.x, component.y, component.width, component.height),
                    box_of(pixels),
                    "{name}"
                );
                let runs = &components.runs[component.first..component.first + component.count];
                let own: Vec<(u32, u32)> = runs
                    .iter()
                    .flat_map(|run| (run.start..run.end).map(|x| (run.y, x)))
                    .map(|(y, x)| (component.y + y, component.x + x))
                    .collect();
                assert_eq!(&own, pixels, "{name}");
            }

            let runs = components.runs.len();
            assert!(Components::find(&bitmap, runs).is_some(), "{name}");
            if runs > 0 {
                assert!(Components::find(&bitmap, runs - 1).is_none(), "{name}");
            }
        }
    }

    /// **Components of one size with the same pixels are one symbol, and no
    /// others are**: the shapes and where each stands, against the flooded
    /// components sorted by their pixels measured from their boxes.
    #[test]
    fn components_with_the_same_pixels_are_one_symbol() {
        let mut merged = 0;
        for (name, bitmap) in specimens() {
            let mut expected: BTreeMap<_, Vec<(u32, u32)>> = BTreeMap::new();
            for component in flooded(&bitmap) {
                let (x, y, width, height) = box_of(&component);
                let shape: Vec<_> = component.iter().map(|&(py, px)| (py - y, px - x)).collect();
                expected
                    .entry((height, width, shape))
                    .or_default()
                    .push((x, y));
            }
            let components = found(&bitmap);
            let shapes: Vec<Shape<'_>> = components.shapes().collect();
            assert_eq!(shapes.len(), expected.len(), "{name}");
            for shape in &shapes {
                let pixels: Vec<(u32, u32)> = shape
                    .runs
                    .iter()
                    .flat_map(|run| (run.start..run.end).map(|x| (run.y, x)))
                    .collect();
                let at: Vec<(u32, u32)> = shape
                    .uses
                    .iter()
                    .map(|&c| (components.components[c].x, components.components[c].y))
                    .collect();
                assert_eq!(
                    expected.get(&(shape.height, shape.width, pixels)),
                    Some(&at),
                    "{name}"
                );
                merged += shape.uses.len() - 1;
            }
            assert!(
                shapes
                    .windows(2)
                    .all(|two| (two[0].height, two[0].width) <= (two[1].height, two[1].width)),
                "{name}: by height, then width"
            );
        }
        assert!(merged > 100, "the specimens repeat shapes: {merged}");
    }

    /// **The symbols drawn where they were found are the bitmap**, each from a
    /// bitmap of its own, by OR, so no shape takes in ink that stands inside
    /// its box and is another component's.
    #[test]
    fn the_symbols_where_they_were_found_are_the_bitmap() {
        for (name, bitmap) in specimens() {
            let components = found(&bitmap);
            let mut page = Bitmap::new(bitmap.width, bitmap.height, 1 << 20).expect("a page");
            for shape in components.shapes() {
                let symbol = shape.bitmap().expect("a shape has pixels");
                for &component in shape.uses {
                    let at = &components.components[component];
                    page.composite(&symbol, at.x, at.y, 0);
                }
            }
            assert_eq!(page, bitmap, "{name}");
        }
    }
}
