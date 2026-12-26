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
//!
//! [`page`] codes a page so: the shapes worth it are a dictionary's symbols, a
//! text region draws them where they stand, and a generic region has the rest.

use super::encode::{adaptive, decisions, pack, region_data, write_adaptive_pixels};
use super::{
    area, iaid_contexts, kind, symbol_code_length, template_bits, Bitmap, Jbig2EncodeError,
    Jbig2Raster, RegionInfo, INT_CONTEXTS, JBIG2_ELEMENT_COST, MAX_JBIG2_SYMBOLS,
    MAX_JBIG2_SYMBOL_PIXELS, MAX_JBIG2_TEXT_INSTANCES, MAX_JBIG2_WORK_MULTIPLE, NOMINAL_AT,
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
    let coded = code_instances(source, &placed(source)?)?;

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

/// `source`'s instances in the order 6.4.5 codes them: by strip, then by S, and
/// those that stand at one place as they were given.
fn placed<'a>(source: &Jbig2TextRegionSource<'a>) -> Result<Vec<Placed<'a>>, Jbig2EncodeError> {
    let rows = i64::from(source.strip_rows);
    let mut out = Vec::with_capacity(source.instances.len());
    for instance in source.instances {
        let known = source.symbols.get(instance.symbol as usize);
        let &(width, height) = known.ok_or(Jbig2EncodeError::NoSymbol {
            symbol: instance.symbol,
            symbols: source.symbols.len(),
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

/// The commonest gap that SBDSOFFSET can take off, the least of equals, or 0
/// where there is none.
fn usual_gap(placed: &[Placed<'_>]) -> i8 {
    let mut counts = [0usize; 32];
    for pair in placed
        .windows(2)
        .filter(|pair| pair[0].strip == pair[1].strip)
    {
        let gap = i64::from(pair[1].instance.x) - pair[0].end;
        if let Some(count) = usize::try_from(gap + 16)
            .ok()
            .and_then(|at| counts.get_mut(at))
        {
            *count += 1;
        }
    }
    // The last of equals is the least of them, taken from the far end.
    let counted = (-16..=15).zip(counts).rev();
    let usual = counted.max_by_key(|&(_, count)| count);
    usual
        .filter(|&(_, count)| count > 0)
        .map_or(0, |(gap, _)| gap)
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

    /// `components` on a bitmap the size of the box around them, after where
    /// its corner is, or `None` for no components.
    fn together(
        &self,
        components: &[usize],
    ) -> Result<Option<(u32, u32, Bitmap)>, Jbig2EncodeError> {
        let boxes = || components.iter().map(|&at| &self.components[at]);
        let (Some(x), Some(y), Some(right), Some(bottom)) = (
            boxes().map(|at| at.x).min(),
            boxes().map(|at| at.y).min(),
            boxes().map(|at| at.x + at.width).max(),
            boxes().map(|at| at.y + at.height).max(),
        ) else {
            return Ok(None);
        };
        let (width, height) = (right - x, bottom - y);
        let mut bitmap = Bitmap::new(width, height, usize::MAX)
            .ok_or(Jbig2EncodeError::BadDimensions { width, height })?;
        for (&component, at) in components.iter().zip(boxes()) {
            blacken(&mut bitmap, self.shape_of(component).2, at.x - x, at.y - y);
        }
        Ok(Some((x, y, bitmap)))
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
        blacken(&mut bitmap, self.runs, 0, 0);
        Some(bitmap)
    }

    /// What it asks of its reader as a symbol, in the units
    /// [`MAX_JBIG2_WORK_MULTIPLE`] counts: to decode it, to export it, to copy
    /// it into the region that draws it, and to draw it at every place.
    fn work(&self) -> u64 {
        let pixels = area(self.width, self.height);
        let packed = u64::from(self.width.div_ceil(8)) * u64::from(self.height);
        let symbol = pixels + INTEGERS + packed + 2 * JBIG2_ELEMENT_COST;
        symbol + self.uses.len() as u64 * (pixels + INTEGERS)
    }

    /// How many runs of the page its dictionary saves coding.
    fn spares(&self) -> u64 {
        self.runs.len() as u64 * (self.uses.len() as u64 - 1)
    }
}

/// The most decisions the integers of one symbol take, or of one instance:
/// three of them, of A.2's 38 at most.
const INTEGERS: u64 = 3 * 38;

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

/// Blackens the pixels of `runs`, which are measured from `(x, y)`.
fn blacken(bitmap: &mut Bitmap, runs: &[Run], x: u32, y: u32) {
    for run in runs {
        let row = (y + run.y) as usize * bitmap.stride;
        let (start, end) = ((x + run.start) as usize, (x + run.end) as usize);
        for index in start / 8..end.div_ceil(8) {
            // The run's part of the byte's eight pixels, the leftmost in bit
            // 7.
            let from = start.saturating_sub(index * 8);
            let to = (end - index * 8).min(8);
            let mask = (0xFF >> from) & !(0xFFu32 >> to);
            if let Some(byte) = bitmap.bits.get_mut(row + index) {
                *byte |= mask as u8;
            }
        }
    }
}

/// How [`page`] codes a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2PageCoding {
    /// As one generic region.
    Generic,
    /// As a dictionary of the shapes it repeats, a text region that places
    /// them and a generic region of the rest, where that is shorter.
    Symbols {
        /// What a second stream costs the file the page goes into, beside the
        /// bytes in it. Where symbols save no more than this, the page is one
        /// generic region.
        overhead: usize,
    },
}

/// A page in T.88's embedded organisation (D.3): the segments a reader is given
/// beside the page's own, and the page's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jbig2Page {
    /// The segments of page 0, for [`crate::Jbig2Params::globals`]: the symbol
    /// dictionary, or nothing where the page is one generic region.
    pub globals: Vec<u8>,
    /// The segments of page 1: its page information and its regions, with no
    /// file header and nothing to end the page or the file.
    pub stream: Vec<u8>,
}

/// Codes a whole page, and loses none of it.
///
/// Every generic region is at template 0, with 6.2.5.7's typical prediction and
/// the adaptive pixels at their nominal places.
///
/// # Errors
/// Any [`Jbig2EncodeError`]: a raster that is not a bitmap, or one whose coding
/// is past what a segment holds.
pub fn page(
    raster: &Jbig2Raster<'_>,
    coding: Jbig2PageCoding,
) -> Result<Jbig2Page, Jbig2EncodeError> {
    let bitmap = pack(raster)?;
    let Jbig2PageCoding::Symbols { overhead } = coding else {
        return one_region(&bitmap, |_, _| {});
    };
    let mut counts = vec![[0; 2]; 1 << template_bits(0)];
    let whole = one_region(&bitmap, |context, pixel| {
        counts[context][usize::from(pixel)] += 1;
    })?;
    let with_symbols = symbols_and_rest(&bitmap, &Costs::of(&counts))?;
    Ok(with_symbols
        .filter(|page| page.globals.len() + page.stream.len() + overhead < whole.stream.len())
        .unwrap_or(whole))
}

/// `bitmap` as one generic region, `seen` told of every decision.
fn one_region(bitmap: &Bitmap, seen: impl FnMut(usize, u8)) -> Result<Jbig2Page, Jbig2EncodeError> {
    let mut stream = Vec::new();
    segment(
        &mut stream,
        0,
        kind::PAGE_INFORMATION,
        &page_information(bitmap),
    )?;
    let region = generic_region(bitmap, 0, 0, seen);
    segment(
        &mut stream,
        1,
        kind::IMMEDIATE_LOSSLESS_GENERIC_REGION,
        &region,
    )?;
    Ok(Jbig2Page {
        globals: Vec::new(),
        stream,
    })
}

/// `bitmap` as symbols, where they stand and the rest, or `None` where no shape
/// is worth a symbol.
fn symbols_and_rest(bitmap: &Bitmap, costs: &Costs) -> Result<Option<Jbig2Page>, Jbig2EncodeError> {
    // A page of more runs than a region may have instances is a dither and not
    // print.
    let Some(found) = Components::find(bitmap, MAX_JBIG2_TEXT_INSTANCES as usize) else {
        return Ok(None);
    };
    let chosen = choose(&found, costs, area(bitmap.width, bitmap.height));
    if chosen.is_empty() {
        return Ok(None);
    }

    let mut symbols = Vec::with_capacity(chosen.len());
    let mut sizes = Vec::with_capacity(chosen.len());
    let mut instances = Vec::new();
    let mut is_symbol = vec![false; found.components.len()];
    for (number, (shape, symbol)) in chosen.into_iter().enumerate() {
        symbols.push(symbol);
        sizes.push((shape.width, shape.height));
        for &component in shape.uses {
            is_symbol[component] = true;
            let Component { x, y, .. } = found.components[component];
            instances.push(Jbig2Instance {
                symbol: number as u32,
                x: x as i32,
                y: y as i32,
            });
        }
    }

    let dictionary = shortest(0..4, |template| {
        dictionary_data(&symbols, template, &nominal(template))
    })?;
    let mut globals = Vec::new();
    segment(&mut globals, 0, kind::SYMBOL_DICTIONARY, &dictionary)?;

    let text = shortest([1, 2, 4, 8], |strip_rows| {
        let mut source = Jbig2TextRegionSource {
            width: bitmap.width,
            height: bitmap.height,
            symbols: &sizes,
            instances: &instances,
            strip_rows,
            offset: 0,
            strips_above: 0,
        };
        source.offset = usual_gap(&placed(&source)?);
        text_region_segment(&source, 0, 0, 0)
    })?;
    let mut stream = Vec::new();
    segment(
        &mut stream,
        1,
        kind::PAGE_INFORMATION,
        &page_information(bitmap),
    )?;
    segment(&mut stream, 2, kind::IMMEDIATE_LOSSLESS_TEXT_REGION, &text)?;

    let rest: Vec<usize> = (0..is_symbol.len()).filter(|&at| !is_symbol[at]).collect();
    if let Some((x, y, rest)) = found.together(&rest)? {
        let region = generic_region(&rest, x, y, |_, _| {});
        segment(
            &mut stream,
            3,
            kind::IMMEDIATE_LOSSLESS_GENERIC_REGION,
            &region,
        )?;
    }
    Ok(Some(Jbig2Page { globals, stream }))
}

/// The shapes of `found` that are worth a symbol, in the order they come, on a
/// page of `pixels`.
///
/// What a symbol asks of its reader is bounded first, so that a page never asks
/// for more than half of what a decoder allows one, nor this for more than a
/// few codings of the page: the shapes that spare the most runs for what they
/// ask go first, and one there is no room for is left to the generic region.
fn choose<'a>(found: &'a Components, costs: &Costs, pixels: u64) -> Vec<(Shape<'a>, Bitmap)> {
    let shapes: Vec<Shape<'a>> = found
        .shapes()
        .filter(|shape| shape.uses.len() > 1)
        .collect();
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&shapes[a], &shapes[b]);
        let of_a = u128::from(a.spares()) * u128::from(b.work());
        let of_b = u128::from(b.spares()) * u128::from(a.work());
        of_b.cmp(&of_a)
    });

    // The text region and the generic region cost their areas.
    let mut work = (pixels * (MAX_JBIG2_WORK_MULTIPLE / 2 - 2)).saturating_sub(INTEGERS);
    let mut drawn = MAX_JBIG2_SYMBOL_PIXELS;
    let mut fit = Vec::new();
    for index in order {
        let asks = shapes[index].work();
        let draws = area(shapes[index].width, shapes[index].height);
        if asks <= work && draws <= drawn && fit.len() < MAX_JBIG2_SYMBOLS as usize {
            work -= asks;
            drawn -= draws;
            fit.push(index);
        }
    }
    fit.sort_unstable();

    let instance = INSTANCE_COST + BIT * u64::from(symbol_code_length(fit.len()));
    fit.into_iter()
        .filter_map(|index| {
            let shape = shapes[index];
            let symbol = shape.bitmap()?;
            let uses = shape.uses.len() as u64;
            let as_symbol = SYMBOL_COST + costs.of_bitmap(&symbol) + uses * instance;
            (as_symbol < uses * costs.on_paper(&shape)?).then_some((shape, symbol))
        })
        .collect()
}

/// A bit, in the 256ths [`Costs`] counts in.
const BIT: u64 = 256;
/// What the integers that size a symbol are taken to cost: its width from the
/// last one's, and its part of its height class.
const SYMBOL_COST: u64 = 8 * BIT;
/// What placing an instance is taken to cost, beside its symbol's number: its
/// gap from the last one, and its row in the strip.
const INSTANCE_COST: u64 = 6 * BIT;

/// What each decision costs in the contexts of a page coded as one generic
/// region at template 0, in 256ths of a bit: a 0 and a 1, by context.
struct Costs(Vec<[u64; 2]>);

impl Costs {
    /// From how often the page decided each, half a decision more of either
    /// than there were, so that one never made costs something and not
    /// everything.
    fn of(counts: &[[u64; 2]]) -> Costs {
        let cost = |count: u64, all: u64| logarithm(2 * all + 2) - logarithm(2 * count + 1);
        Costs(
            counts
                .iter()
                .map(|&[white, black]| [cost(white, white + black), cost(black, white + black)])
                .collect(),
        )
    }

    /// What `bitmap` costs as a symbol's pixels.
    fn of_bitmap(&self, bitmap: &Bitmap) -> u64 {
        let mut total = 0;
        decisions(bitmap, 0, false, &NOMINAL_AT[0], |context, pixel| {
            total += self.0[context][usize::from(pixel)];
        });
        total
    }

    /// What `shape` costs the page at each place it stands, alone on white
    /// paper: its pixels, and those whose contexts it is in, which reach three
    /// columns before it, four after it and two rows below (Figure 8), less
    /// what the paper would.
    fn on_paper(&self, shape: &Shape<'_>) -> Option<u64> {
        let (width, height) = (shape.width.checked_add(7)?, shape.height.checked_add(2)?);
        let mut bitmap = Bitmap::new(width, height, usize::MAX)?;
        blacken(&mut bitmap, shape.runs, 3, 0);
        let paper = self.0[0][0] * area(width, height);
        Some(self.of_bitmap(&bitmap).saturating_sub(paper))
    }
}

/// The logarithm of `value` to base 2 in 256ths, rounded down, in integers
/// (ruling 4). There is none of 0, which is taken as 1.
fn logarithm(value: u64) -> u64 {
    let value = value.max(1);
    let whole = value.ilog2();
    // `value` over the power of two below it, which is in 1..2, in units of
    // 2^-31. Its square is in 1..4: whether that is past 2 is the logarithm's
    // next bit, and what is left after halving it holds the rest.
    let mut ratio = (value << (63 - whole)) >> 32;
    let mut out = u64::from(whole);
    for _ in 0..8 {
        ratio *= ratio;
        let past = ratio >> 63;
        out = (out << 1) | past;
        ratio >>= 31 + past;
    }
    out
}

/// What `code` gives for the choice it is shortest for, the first of equals.
fn shortest(
    choices: impl IntoIterator<Item = u8>,
    code: impl FnMut(u8) -> Result<Vec<u8>, Jbig2EncodeError>,
) -> Result<Vec<u8>, Jbig2EncodeError> {
    let coded: Vec<Vec<u8>> = choices.into_iter().map(code).collect::<Result<_, _>>()?;
    Ok(coded.into_iter().min_by_key(Vec::len).unwrap_or_default())
}

/// The adaptive pixels of `template` where its figure has them.
fn nominal(template: u8) -> [(i8, i8); 4] {
    NOMINAL_AT[usize::from(template)].map(|(x, y)| (x as i8, y as i8))
}

/// 7.4.6's segment data for `bitmap` at `(x, y)`, `seen` told of every
/// decision.
fn generic_region(bitmap: &Bitmap, x: u32, y: u32, mut seen: impl FnMut(usize, u8)) -> Vec<u8> {
    let mut coder = MqEncoder::new(1 << template_bits(0));
    decisions(bitmap, 0, true, &NOMINAL_AT[0], |context, pixel| {
        seen(context, pixel);
        coder.encode_at(context, pixel);
    });
    let info = RegionInfo {
        width: bitmap.width,
        height: bitmap.height,
        x,
        y,
        op: 0,
        coloured: false,
    };
    region_data(&info, 0, true, &nominal(0), &coder.flush())
}

/// 7.4.8's segment data for a page of `bitmap`'s size: its resolutions unknown,
/// its flags bit 0 for a page that ends up lossless and 0 for the rest, which
/// is a white page drawn on by OR, and not striped.
fn page_information(bitmap: &Bitmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(19);
    for field in [bitmap.width, bitmap.height, 0, 0] {
        out.extend_from_slice(&field.to_be_bytes());
    }
    out.push(0x01);
    out.extend_from_slice(&0u16.to_be_bytes());
    out
}

/// Appends segment `number`: 7.2's header, in its short form, and `data`.
///
/// A dictionary is number 0, on page 0, and retained; a text region refers to
/// it, for the last time; and all else is page 1's and refers to nothing.
fn segment(out: &mut Vec<u8>, number: u8, kind: u8, data: &[u8]) -> Result<(), Jbig2EncodeError> {
    // All ones is 7.2.7's length not known.
    let length = u32::try_from(data.len())
        .ok()
        .filter(|&length| length != u32::MAX)
        .ok_or(Jbig2EncodeError::TooLong { bytes: data.len() })?;
    out.extend_from_slice(&u32::from(number).to_be_bytes());
    out.push(kind);
    // 7.2.4: how many segments it refers to in the top three bits, and from
    // the lowest whether it and each of those is referred to again; then their
    // numbers.
    let (references, page): (&[u8], u8) = match kind {
        kind::SYMBOL_DICTIONARY => (&[1], 0),
        kind::IMMEDIATE_LOSSLESS_TEXT_REGION => (&[1 << 5, 0], 1),
        _ => (&[0], 1),
    };
    out.extend_from_slice(references);
    out.push(page);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dictionary_segment, test_page};
    use super::super::{
        composite_signed, decode_measured, symbol_dictionary, text_region, Jbig2Params,
        Jbig2Refusal, Segment, Work,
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

    /// Numbers that are the same on every run and look like none in particular.
    struct Random(u64);

    impl Random {
        fn below(&mut self, bound: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % u64::from(bound)) as u32
        }
    }

    fn raster(bitmap: &Bitmap) -> Jbig2Raster<'_> {
        Jbig2Raster {
            width: bitmap.width,
            height: bitmap.height,
            stride: bitmap.stride,
            data: &bitmap.bits,
        }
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
            false,
            &mut refusals,
        );
        assert_eq!(refusals, []);
        let (info, bitmap, _) = read.expect("the region decodes");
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
        let mut random = Random(7);
        let mut below = |bound: u32| random.below(bound);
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
        let (_, read, _) = text_region(
            &segment,
            &symbols,
            &[],
            1 << 24,
            &mut Work::new(1 << 24),
            false,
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

    /// A letter of sorts: a stroke two pixels wide that wanders about a cell.
    fn letter(width: u32, height: u32, seed: u64) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, 1 << 10).expect("a cell");
        let mut random = Random(seed);
        let (mut x, mut y) = (width / 2, height / 2);
        for _ in 0..3 * width {
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                bitmap.set(x + dx, y + dy, 1);
            }
            match random.below(4) {
                0 => x = (x + 2).min(width - 2),
                1 => x = x.saturating_sub(2),
                2 => y = (y + 2).min(height - 2),
                _ => y = y.saturating_sub(2),
            }
        }
        bitmap
    }

    /// A page of print: a dozen letters in lines, whole and no two touching.
    fn print(width: u32, height: u32) -> Bitmap {
        let letters: Vec<Bitmap> = (0..12)
            .map(|seed| letter(10 + seed as u32 % 5, 16, seed))
            .collect();
        let mut page = Bitmap::new(width, height, 1 << 20).expect("a page");
        let mut random = Random(3);
        for y in (0..=height - 16).step_by(19) {
            let mut x = 0;
            while x + 14 <= width {
                let letter = &letters[random.below(12) as usize];
                page.composite(letter, x, y, 0);
                x += letter.width + 1 + random.below(3);
            }
        }
        page
    }

    /// `page` with what else a scan has: a frame around some of the print, a
    /// scratch through more of it, and dust.
    fn soiled(mut page: Bitmap) -> Bitmap {
        let (width, height) = (page.width, page.height);
        for x in width / 4..width / 2 {
            page.set(x, height / 3, 1);
            page.set(x, height / 2, 1);
        }
        for y in height / 3..height / 2 {
            page.set(width / 4, y, 1);
            page.set(width / 2, y, 1);
        }
        for step in 0..width.min(height) / 2 {
            page.set(width - 1 - step, height / 2 + step, 1);
        }
        let mut random = Random(29);
        for _ in 0..60 {
            page.set(random.below(width), random.below(height), 1);
        }
        page
    }

    fn coded(page: &Bitmap, coding: Jbig2PageCoding) -> Jbig2Page {
        super::page(&raster(page), coding).expect("a page")
    }

    /// `coded` decoded for an image of `like`'s size, which is as little as its
    /// reader may give it to work with, and held to half of that.
    fn read_back(coded: &Jbig2Page, like: &Bitmap) -> Bitmap {
        let params = Jbig2Params {
            globals: &coded.globals,
            width: like.width,
            height: like.height,
            work_ceiling: Some(area(like.width, like.height)),
        };
        let mut refusals = Vec::new();
        let (bits, extent) =
            decode_measured(&coded.stream, &params, like.bits.len(), &mut refusals);
        assert_eq!(refusals, []);
        let half = area(like.width, like.height) * MAX_JBIG2_WORK_MULTIPLE / 2;
        assert!(extent.work <= half, "{} of {half} units", extent.work);
        Bitmap {
            bits: bits.expect("the page decodes"),
            ..like.clone()
        }
    }

    /// The types of a page's segments, in order.
    fn kinds(mut stream: &[u8]) -> Vec<u8> {
        let mut kinds = Vec::new();
        while let [_, _, _, _, kind, count, rest @ ..] = stream {
            kinds.push(*kind);
            let rest = &rest[usize::from(count >> 5) + 1..];
            let (length, rest) = rest.split_first_chunk().expect("a length");
            stream = &rest[u32::from_be_bytes(*length) as usize..];
        }
        kinds
    }

    /// **A scan of repeated letters decodes to itself, exactly**, from fewer
    /// bytes than as one region: print alone, which leaves nothing for a
    /// generic region, and with what is no symbol among it, over widths that
    /// end a byte and ones that do not.
    #[test]
    fn a_scan_of_repeated_glyphs_decodes_to_itself() {
        for (width, height) in [(400, 304), (403, 311), (257, 700)] {
            let print = print(width, height);
            let scan = soiled(print.clone());
            for (page, expected) in [
                (
                    &print,
                    &[kind::PAGE_INFORMATION, kind::IMMEDIATE_LOSSLESS_TEXT_REGION][..],
                ),
                (
                    &scan,
                    &[
                        kind::PAGE_INFORMATION,
                        kind::IMMEDIATE_LOSSLESS_TEXT_REGION,
                        kind::IMMEDIATE_LOSSLESS_GENERIC_REGION,
                    ],
                ),
            ] {
                let symbols = coded(page, Jbig2PageCoding::Symbols { overhead: 0 });
                assert!(read_back(&symbols, page) == *page, "{width} x {height}");
                assert_eq!(kinds(&symbols.globals), [kind::SYMBOL_DICTIONARY]);
                assert_eq!(kinds(&symbols.stream), expected, "{width} x {height}");

                let whole = coded(page, Jbig2PageCoding::Generic);
                assert!(read_back(&whole, page) == *page, "{width} x {height}");
                let bytes = symbols.globals.len() + symbols.stream.len();
                assert!(
                    bytes < whole.stream.len(),
                    "{bytes} of {}",
                    whole.stream.len()
                );
            }
        }
    }

    /// One generic region is what the page says it is: its information and the
    /// region [`crate::jbig2_generic_region_segment`] writes, on page 1 with
    /// nothing after them.
    #[test]
    fn a_page_of_one_region_is_its_information_and_the_region() {
        let page = soiled(print(121, 60));
        let region = crate::jbig2_generic_region_segment(
            &crate::Jbig2GenericSource {
                width: 121,
                height: 60,
                template: 0,
                tpgdon: true,
                at: nominal(0),
                stride: page.stride,
                data: &page.bits,
            },
            0,
            0,
            0,
        )
        .expect("a region");
        let mut expected = vec![0, 0, 0, 0, 48, 0, 1, 0, 0, 0, 19];
        expected.extend([0, 0, 0, 121, 0, 0, 0, 60, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]);
        expected.extend([0, 0, 0, 1, 39, 0, 1]);
        expected.extend((region.len() as u32).to_be_bytes());
        expected.extend(&region);
        let coded = coded(&page, Jbig2PageCoding::Generic);
        assert_eq!(coded.globals, []);
        assert!(coded.stream == expected);
    }

    /// **Where symbols do not shorten a page it is one region**, the bytes
    /// [`Jbig2PageCoding::Generic`] gives: white paper, noise, one letter only
    /// twice, and print that saves what the second stream costs and no more.
    #[test]
    fn a_page_symbols_do_not_shorten_is_one_region() {
        let blank = Bitmap::new(90, 50, 1 << 10).expect("a page");
        let noise = speckled(300, 200, 2, 1);
        let mut pair = Bitmap::new(90, 50, 1 << 10).expect("a page");
        for x in [10, 40] {
            pair.composite(&letter(14, 16, 4), x, 20, 0);
        }
        for page in [&blank, &noise, &pair] {
            let symbols = coded(page, Jbig2PageCoding::Symbols { overhead: 0 });
            assert!(symbols == coded(page, Jbig2PageCoding::Generic));
            assert!(read_back(&symbols, page) == *page);
        }

        let page = print(400, 304);
        let whole = coded(&page, Jbig2PageCoding::Generic);
        let symbols = coded(&page, Jbig2PageCoding::Symbols { overhead: 0 });
        let saved = whole.stream.len() - symbols.globals.len() - symbols.stream.len();
        for (overhead, expected) in [(saved - 1, &symbols), (saved, &whole)] {
            let coded = coded(&page, Jbig2PageCoding::Symbols { overhead });
            assert!(coded == *expected, "an overhead of {overhead}");
        }
    }

    /// **A page of diagonal lines is one its reader draws.** The lines that run
    /// its whole height are one shape, whose box is half the page, and drawing
    /// every one of them from a dictionary is more than a decoder allows. They
    /// stay in the generic region, and the print below them is symbols still.
    #[test]
    fn a_hatched_page_is_inside_the_decoders_budget() {
        let print = print(400, 120);
        let mut page = drawn(400, 330, |x, y| y < 200 && (x + y) % 3 == 0);
        page.composite(&print, 0, 210, 0);

        let components = found(&page);
        let lines = components
            .shapes()
            .max_by_key(|shape| shape.uses.len() as u64 * area(shape.width, shape.height))
            .expect("the lines");
        assert_eq!((lines.width, lines.height), (200, 200));
        let allowed = area(page.width, page.height) * MAX_JBIG2_WORK_MULTIPLE;
        assert!(lines.work() > allowed, "{} of {allowed}", lines.work());

        let symbols = coded(&page, Jbig2PageCoding::Symbols { overhead: 0 });
        assert!(read_back(&symbols, &page) == page);
        assert_eq!(
            kinds(&symbols.stream),
            [
                kind::PAGE_INFORMATION,
                kind::IMMEDIATE_LOSSLESS_TEXT_REGION,
                kind::IMMEDIATE_LOSSLESS_GENERIC_REGION
            ]
        );
    }

    /// Exact at the powers of two, and rounded down between them.
    #[test]
    fn the_logarithm_is_in_256ths() {
        for power in 0..64 {
            assert_eq!(logarithm(1 << power), 256 * power);
        }
        // 1.58496, 3.32193 and 9.96578, and as near 64 as there is.
        assert_eq!(
            [3, 10, 1000, u64::MAX].map(logarithm),
            [405, 850, 2551, 64 * 256 - 1]
        );
        assert_eq!(logarithm(0), 0);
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
