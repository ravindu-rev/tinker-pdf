//! The lossless process of T.81 Annex H, Huffman-coded: SOF3.
//!
//! There is no transform, no quantisation and no block. The data unit is one
//! sample (H.1.1), of 2 to 16 bits: each is predicted from the samples left of
//! it and above it by one of Table H.1's seven predictors, which the scan's
//! header names, and what is coded is the difference, modulo 2^16, by the
//! categories of Table H.2 (H.1.2.1, H.1.2.2). A scan's point transform divided
//! the samples by `2^Pt` before that, and the decoder multiplies them back
//! (A.4, H.2.2).
//!
//! The first line of a scan, and of each restart interval, has no line above it
//! to be predicted from: its first sample is predicted as `2^(P − Pt − 1)` and
//! the rest by the sample to the left, whatever predictor the scan names. The
//! first sample of any other line is predicted by the one above it (H.1.2.1).
//!
//! What shares the rest of [`super`] — the marker walk, the Huffman reader, the
//! strips, the colour — is there. What is here is what stands in for a DCT
//! frame's coefficients: the samples as they are decoded ([`Lines`]), and how a
//! strip of an image is painted from them at each scale ([`paint_lines`]).

use super::{converted, extend, BitReader, BlockRow, Component, HuffmanTable, JpegColor, RowDone};
use crate::raster::scale_to_8;
use crate::JpegError;

/// What a scan's header says of how its samples are coded (B.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    /// `Ss`: which of Table H.1's predictors, 1 to 7.
    predictor: u8,
    /// `Pt`: the bits the samples were divided by before they were coded.
    point: u32,
}

impl Selection {
    /// The selection of a scan of a frame of `precision` bits whose header has
    /// `predictor` for `Ss`, `None` where it ends before that, and `point` for
    /// `Al`.
    ///
    /// A predictor that Table H.1 does not have, and the 0 it keeps for a
    /// differential frame (Annex J), is refused, and so is a point transform of
    /// as many bits as a sample has, which would leave nothing of it.
    pub(super) fn of(
        predictor: Option<u8>,
        point: u32,
        precision: u8,
    ) -> Result<Selection, JpegError> {
        let predictor = predictor.ok_or(JpegError::Truncated)?;
        if !(1..=7).contains(&predictor) || point >= u32::from(precision) {
            return Err(JpegError::Lossless);
        }
        Ok(Selection { predictor, point })
    }

    /// Table H.1: a sample's prediction from the one to its left, the one above
    /// it and the one above that to the left, in full precision and without
    /// clamping, each halving an arithmetic shift.
    fn predict(self, left: i32, above: i32, corner: i32) -> i32 {
        match self.predictor {
            1 => left,
            2 => above,
            3 => corner,
            4 => left + above - corner,
            5 => left + ((above - corner) >> 1),
            6 => above + ((left - corner) >> 1),
            _ => (left + above) >> 1,
        }
    }
}

/// The lines of one component that a frame's scans decode its samples into: the
/// whole image's, or one strip's for a frame that streams.
///
/// A sample is held as the frame has it, its point transform multiplied back. One
/// that no scan reached is the middle level, as a DCT-based frame's is.
#[derive(Clone, Default)]
pub(super) struct Lines {
    /// Samples a line: the component's own, filled up to a whole MCU.
    stride: usize,
    /// The first line held, and how many there are from there on.
    first: usize,
    count: usize,
    /// The level a sample is until it is decoded: `2^(P−1)`.
    middle: u16,
    /// The line above `first` and then the lines themselves, so that a strip's
    /// first line is predicted from the last of the strip before it.
    samples: Vec<u16>,
}

impl Lines {
    fn new(stride: usize, count: usize, middle: u16) -> Lines {
        Lines {
            stride,
            first: 0,
            count,
            middle,
            samples: vec![middle; stride * (count + 1)],
        }
    }

    /// The bytes held.
    pub(super) fn held(&self) -> usize {
        self.samples.len().saturating_mul(2)
    }

    /// Where sample `x` of line `y` is in `samples`, when it is held.
    fn at(&self, x: usize, y: usize) -> Option<usize> {
        let line = y
            .checked_sub(self.first)
            .filter(|&line| line < self.count)?;
        (x < self.stride).then(|| (line + 1) * self.stride + x)
    }

    /// Line `y`, filled up to a whole MCU, when it is held.
    fn line(&self, y: usize) -> Option<&[u16]> {
        let at = self.at(0, y)?;
        self.samples.get(at..at + self.stride)
    }

    /// Moves on to the lines after the ones held, keeping the last of those for
    /// the first of the next to be predicted from.
    pub(super) fn next_strip(&mut self) {
        let last = self.count * self.stride;
        if last == 0 || last + self.stride > self.samples.len() {
            return;
        }
        self.samples.copy_within(last..last + self.stride, 0);
        if let Some(rest) = self.samples.get_mut(self.stride..) {
            rest.fill(self.middle);
        }
        self.first += self.count;
    }
}

/// Sizes the lines of a lossless frame's components, returning the MCU grid: the
/// whole image's, or one strip's when the frame `streams`.
///
/// `None` when the image would exceed the output cap, asked before anything is
/// allocated, as [`super::allocate`] asks it.
pub(super) fn allocate(
    components: &mut [Component],
    (width, height): (usize, usize),
    max_output: usize,
    streams: bool,
    precision: u8,
) -> Option<(usize, usize)> {
    let samples = width
        .saturating_mul(height)
        .saturating_mul(components.len());
    if samples > max_output {
        return None;
    }
    let h_max = components.iter().map(|c| c.h).max().unwrap_or(1).max(1);
    let v_max = components.iter().map(|c| c.v).max().unwrap_or(1).max(1);
    // A.2.4: an interleaved component's lines and columns are filled up to whole
    // MCUs of `H` samples by `V`.
    let mcus = (width.div_ceil(h_max), height.div_ceil(v_max));
    let middle = 1u16 << (precision - 1);
    for component in components.iter_mut() {
        // A.1.1: the component's own samples.
        component.scan_x = (width * component.h).div_ceil(h_max);
        component.scan_y = (height * component.v).div_ceil(v_max);
        // What a painter counts as a block row is eight lines.
        component.blocks_x = component.scan_x.div_ceil(8);
        component.blocks_y = component.scan_y.div_ceil(8);
        component.row_base = 0;
        component.rows_held = component.blocks_y;
        let lines = mcus.1 * component.v;
        let held = match streams {
            true => lines.min(8 * component.v),
            false => lines,
        };
        component.lines = Lines::new(mcus.0 * component.h, held, middle);
    }
    Some(mcus)
}

/// A lossless scan: its bytes, and all that its frame and the segments before it
/// say of them.
pub(super) struct Scan<'a> {
    pub(super) data: &'a [u8],
    /// The components it has, in the order each MCU has them.
    pub(super) parts: &'a [usize],
    pub(super) tables: &'a [HuffmanTable],
    /// MCUs an interval has, or 0 where nothing restarts.
    pub(super) restart_interval: usize,
    pub(super) selection: Selection,
    pub(super) precision: u8,
    /// The frame's grid of MCUs, which an interleaved scan has.
    pub(super) mcus: (usize, usize),
}

/// Decodes one scan into the components' lines.
///
/// Returns false when the entropy-coded data ran out, a table was missing or had
/// no such code, a category was past Table H.2's, or a sample came out with more
/// bits than the frame says it has, which no difference of a lossless encoder
/// makes: it is held at the largest there is. What was decoded stays, and what
/// was not is the middle level.
///
/// Adds to `steps` each sample decoded and what the reader took. A scan ends where
/// its data does, so it decodes no more samples than the data has bits.
pub(super) fn decode_scan(
    scan: &Scan<'_>,
    components: &mut [Component],
    mut row_done: Option<RowDone<'_>>,
    steps: &mut u64,
) -> bool {
    // A.2.2 and A.2.3: one component alone is its own samples in raster order,
    // and several are interleaved MCU by MCU.
    let alone = scan.parts.len() == 1;
    let (units_x, units_y) = match scan.parts.first().and_then(|&index| components.get(index)) {
        None => return false,
        Some(component) if alone => (component.scan_x, component.scan_y),
        Some(_) => scan.mcus,
    };

    let mut reader = BitReader::new(scan.data);
    let mut decoded = 0u64;
    let mut within = true;
    let mut complete = true;
    // The MCU the interval being decoded began at, and how many of its MCUs are
    // still to come. H.1.1 has an interval a whole number of rows of MCUs; one
    // that is not predicts the rest of the line it begins in as its first.
    let mut began = (0usize, 0usize);
    let mut left = match scan.restart_interval {
        0 => usize::MAX,
        interval => interval,
    };

    'scan: for uy in 0..units_y {
        for ux in 0..units_x {
            if left == 0 {
                reader.restart();
                began = (ux, uy);
                left = scan.restart_interval;
            }
            left -= 1;

            for &index in scan.parts {
                let Some(component) = components.get_mut(index) else {
                    complete = false;
                    break 'scan;
                };
                let table = scan.tables.get(component.dc_table);
                let (h, v) = match alone {
                    true => (1, 1),
                    false => (component.h, component.v),
                };
                for down in 0..v {
                    for across in 0..h {
                        let (x, y) = (ux * h + across, uy * v + down);
                        let place = if uy != began.1 || down != 0 {
                            match x {
                                0 => Place::LineStart,
                                _ => Place::Inside,
                            }
                        } else if ux == began.0 && across == 0 {
                            Place::IntervalStart
                        } else {
                            Place::FirstLine
                        };
                        let at = component.lines.at(x, y);
                        let difference = table.and_then(|table| difference(&mut reader, table));
                        let (Some(at), Some(difference)) = (at, difference) else {
                            complete = false;
                            break 'scan;
                        };
                        decoded += 1;
                        within &= reconstruct(&mut component.lines, at, place, difference, scan);
                    }
                }
            }
        }
        // Every unit of row `uy` is decoded.
        if let Some(row_done) = row_done.as_mut() {
            row_done(uy, components);
        }
    }

    *steps = steps.saturating_add(decoded).saturating_add(reader.steps);
    complete && within
}

/// Where a sample stands, which decides what it is predicted from (H.1.2.1).
#[derive(Clone, Copy)]
enum Place {
    /// The first of a scan or a restart interval: from nothing.
    IntervalStart,
    /// Another of that line: from the one to its left.
    FirstLine,
    /// The first of any other line: from the one above it.
    LineStart,
    /// Any other: as the scan's predictor has it.
    Inside,
}

/// The next difference, or `None` where the data has none: it ends, no code of
/// the table's begins there, or the category is past Table H.2's sixteen.
fn difference(reader: &mut BitReader<'_>, table: &HuffmanTable) -> Option<i32> {
    let category = u32::from(reader.huffman(table)?);
    let difference = match category {
        0..=15 => extend(reader.bits(category), category),
        // Table H.2: the one difference of its category, and no bits after it.
        16 => 32_768,
        _ => return None,
    };
    (!reader.exhausted).then_some(difference)
}

/// Predicts the sample at `at`, adds `difference` modulo 2^16 and keeps it, its
/// point transform multiplied back. Returns whether it has no more bits than the
/// frame's samples do.
fn reconstruct(
    lines: &mut Lines,
    at: usize,
    place: Place,
    difference: i32,
    scan: &Scan<'_>,
) -> bool {
    let point = scan.selection.point;
    // A neighbour as it was coded: the sample held, the point transform's
    // multiplication taken back out.
    let neighbour = |back: usize| {
        let held = at.checked_sub(back).and_then(|at| lines.samples.get(at));
        i32::from(held.copied().unwrap_or(0) >> point)
    };
    let stride = lines.stride;
    let prediction = match place {
        Place::IntervalStart => 1 << (u32::from(scan.precision) - point - 1),
        Place::FirstLine => neighbour(1),
        Place::LineStart => neighbour(stride),
        Place::Inside => scan.selection.predict(
            neighbour(1),
            neighbour(stride),
            neighbour(stride.saturating_add(1)),
        ),
    };
    // A.5: the sum's low sixteen bits.
    let sample = ((prediction + difference) as u32 & 0xFFFF) << point;
    let top = (1u32 << scan.precision) - 1;
    if let Some(slot) = lines.samples.get_mut(at) {
        *slot = sample.min(top) as u16;
    }
    sample <= top
}

/// A sample of `precision` bits as a plane has it: narrowed to eight as a
/// twelve-bit frame's is, or its own fewer, which [`convert_narrow`] widens.
fn plane_level(sample: u16, precision: u8) -> u8 {
    (sample >> precision.saturating_sub(8)) as u8
}

/// Writes the eight lines of a component that are block row `by` into its plane
/// at the plane's scale: the samples themselves at full size, and at `N/8` the
/// mean, rounded to nearest, of the `8/N` by `8/N` each reduced sample covers,
/// the last cut where the component ends (`docs/design/jpeg-speed.md`, "A
/// lossless frame's scales").
pub(super) fn paint_lines(row: BlockRow<'_>) {
    let BlockRow {
        plane,
        component,
        by,
        width,
        precision,
        ..
    } = row;
    let step = 8 / plane.n.clamp(1, 8);
    let own = component.scan_x;
    for py in 0..plane.n {
        let at = ((by - plane.first) * plane.n + py) * width;
        let Some(out) = plane.samples.get_mut(at..at + width) else {
            continue;
        };
        let top = by * 8 + py * step;
        let bottom = (top + step).min(component.scan_y);
        let lines: Vec<&[u16]> = (top..bottom)
            .filter_map(|y| component.lines.line(y)?.get(..own))
            .collect();
        let across = plane.across;
        match lines[..] {
            [] => {}
            [line] if step == 1 => {
                for (x, slot) in out.iter_mut().enumerate() {
                    if let Some(&sample) = line.get(across.of(x)) {
                        *slot = plane_level(sample, precision);
                    }
                }
            }
            _ => {
                // The reduced sample the last column read, and its level.
                let mut last = (usize::MAX, 0u8);
                for (x, slot) in out.iter_mut().enumerate() {
                    let column = across.of(x);
                    if column != last.0 {
                        let covered = column * step..(column * step + step).min(own);
                        last = (column, plane_level(mean(&lines, covered), precision));
                    }
                    *slot = last.1;
                }
            }
        }
    }
}

/// The mean of the samples `covered` of each of `lines`, rounded to nearest.
fn mean(lines: &[&[u16]], covered: core::ops::Range<usize>) -> u16 {
    let covered = lines.iter().filter_map(|line| line.get(covered.clone()));
    let (sum, count) = covered
        .flatten()
        .fold((0u32, 0u32), |(sum, count), &sample| {
            (sum + u32::from(sample), count + 1)
        });
    // At most sixty-four samples of sixteen bits.
    ((sum + count / 2) / count.max(1)) as u16
}

/// Interleaves one image row from the components' lines into `out`, as
/// [`super::convert`] does, of samples of fewer than eight bits: the colour is
/// converted at the frame's own precision and then widened, so that a luminance
/// coding's middle level is one, whatever the bits.
pub(super) fn convert_narrow(
    color: JpegColor,
    converts: bool,
    precision: u8,
    lines: &[&[u8]; 4],
    out: &mut [u8],
) {
    let top = (1u32 << precision) - 1;
    for (x, pixel) in out.chunks_exact_mut(color.components()).enumerate() {
        let coded = lines.map(|line| u16::from(line.get(x).copied().unwrap_or(0)));
        let samples = converted(color, converts, coded, precision);
        for (slot, sample) in pixel.iter_mut().zip(samples) {
            *slot = scale_to_8(u32::from(sample), top);
        }
    }
}

/// A component's samples over a whole image of `width` by `height`, each
/// replicated over the columns and rows it covers, `middle` where there is none.
pub(super) fn plane(
    component: &Component,
    (width, height): (usize, usize),
    (h_max, v_max): (usize, usize),
    middle: u16,
) -> Vec<u16> {
    let mut plane = vec![middle; width * height];
    for (y, out) in plane.chunks_exact_mut(width.max(1)).enumerate() {
        let Some(line) = component.lines.line(y * component.v / v_max) else {
            continue;
        };
        for (x, slot) in out.iter_mut().enumerate() {
            if let Some(&sample) = line.get(x * component.h / h_max) {
                *slot = sample;
            }
        }
    }
    plane
}

#[cfg(test)]
mod tests;
