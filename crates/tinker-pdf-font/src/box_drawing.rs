//! A face of the characters that boxes and blocks are drawn with, U+2500 to
//! U+259F, made here and not read out of a file.
//!
//! What they draw holds together only where they meet: a line that goes out of one
//! character's cell goes on in the next one's, along the line of text and down to the
//! one below. So a glyph of theirs is as wide as the text's characters are and as high
//! as its lines are apart, which a face that was drawn beforehand cannot know; and
//! each is a few rectangles, which the names Unicode gives them state (`BOX DRAWINGS
//! DOWN HEAVY AND RIGHT LIGHT`). [`face`] draws them to a [`Cell`], as a TrueType
//! program of a thousand units to the em with nothing in it but them.
//!
//! A light line is a tenth of the cell's width thick, a heavy one twice that, and the
//! two of a double one are as far apart as each is thick. A line that leaves its cell
//! goes half its thickness past the edge, since two that only touch show a seam
//! where a pixel is part of each.

use crate::subset::assemble;

/// The cell that every glyph of the face fills, in thousandths of an em.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The advance of the text's characters.
    pub width: i16,
    /// How far the cell reaches above the baseline.
    pub ascent: i16,
    /// How far it reaches below, a positive number.
    pub descent: i16,
}

/// The first character of the face and the last.
const FIRST: u32 = 0x2500;
const LAST: u32 = 0x259F;

/// Units to the em.
const UNITS: u16 = 1_000;

/// Whether the face draws `ch`.
#[must_use]
pub fn is_drawn(ch: char) -> bool {
    (FIRST..=LAST).contains(&u32::from(ch))
}

/// The lines that go from the middle of each of U+2500 to U+257F to the edges of its
/// cell, two bits to each: to the left in the lowest, then up, to the right and down;
/// 1 for a light line or a single one, 2 for a heavy one and 3 for a double one, by
/// the characters' names. Nought is for those that are drawn in another way.
const ARMS: [u8; 128] = [
    0x11, 0x22, 0x44, 0x88, 0x00, 0x00, 0x00, 0x00, // 2500
    0x00, 0x00, 0x00, 0x00, 0x50, 0x60, 0x90, 0xA0, // 2508
    0x41, 0x42, 0x81, 0x82, 0x14, 0x24, 0x18, 0x28, // 2510
    0x05, 0x06, 0x09, 0x0A, 0x54, 0x64, 0x58, 0x94, // 2518
    0x98, 0x68, 0xA4, 0xA8, 0x45, 0x46, 0x49, 0x85, // 2520
    0x89, 0x4A, 0x86, 0x8A, 0x51, 0x52, 0x61, 0x62, // 2528
    0x91, 0x92, 0xA1, 0xA2, 0x15, 0x16, 0x25, 0x26, // 2530
    0x19, 0x1A, 0x29, 0x2A, 0x55, 0x56, 0x65, 0x66, // 2538
    0x59, 0x95, 0x99, 0x5A, 0x69, 0x96, 0xA5, 0x6A, // 2540
    0xA6, 0x9A, 0xA9, 0xAA, 0x00, 0x00, 0x00, 0x00, // 2548
    0x33, 0xCC, 0x70, 0xD0, 0xF0, 0x43, 0xC1, 0xC3, // 2550
    0x34, 0x1C, 0x3C, 0x07, 0x0D, 0x0F, 0x74, 0xDC, // 2558
    0xFC, 0x47, 0xCD, 0xCF, 0x73, 0xD1, 0xF3, 0x37, // 2560
    0x1D, 0x3F, 0x77, 0xDD, 0xFF, 0x00, 0x00, 0x00, // 2568
    0x00, 0x00, 0x00, 0x00, 0x01, 0x04, 0x10, 0x40, // 2570
    0x02, 0x08, 0x20, 0x80, 0x21, 0x84, 0x12, 0x48, // 2578
];

const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

/// A point of an outline and whether it is on the curve.
type Point = (i32, i32, bool);

/// One glyph while it is drawn: its contours, all wound one way, so that where two of
/// them lie over each other both are ink.
struct Pen {
    cell: Cell,
    contours: Vec<Vec<Point>>,
}

/// The face's program: a glyph for each character of [`is_drawn`]'s, `cell.width`
/// wide, and an empty one before them.
#[must_use]
pub fn face(cell: Cell) -> Vec<u8> {
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    // `.notdef`, which has no outline.
    loca.extend_from_slice(&0u32.to_be_bytes());
    let mut bearings = vec![0i16];
    let mut bounds = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
    let (mut most_points, mut most_contours) = (0, 0);
    for code in FIRST..=LAST {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        let mut pen = Pen {
            cell,
            contours: Vec::new(),
        };
        pen.character(code);
        most_contours = most_contours.max(pen.contours.len() as u16);
        most_points = most_points.max(pen.contours.iter().map(Vec::len).sum::<usize>() as u16);
        let own = pen.write(&mut glyf);
        bearings.push(own[0]);
        for (all, own) in bounds.iter_mut().zip(own).take(2) {
            *all = (*all).min(own);
        }
        for (all, own) in bounds.iter_mut().zip(own).skip(2) {
            *all = (*all).max(own);
        }
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
    let glyphs = bearings.len() as u16;

    let mut out = Table::default();
    // `head`: version 1.0, no checksum yet, the em, and offsets of four bytes.
    out.longs(&[0x0001_0000, 0x0001_0000, 0, 0x5F0F_3CF5]);
    out.shorts(&[0, UNITS as i16]);
    out.longs(&[0; 4]);
    out.shorts(&bounds);
    out.shorts(&[0, 8, 2, 1, 0]);
    let head = out.take();
    // `hhea`: one advance for every glyph.
    out.longs(&[0x0001_0000]);
    let widest = bounds[2];
    out.shorts(&[cell.ascent, -cell.descent, 0, cell.width]);
    out.shorts(&[bounds[0], cell.width.saturating_sub(widest), widest]);
    out.shorts(&[1, 0, 0, 0, 0, 0, 0, 0, 1]);
    let hhea = out.take();
    // `maxp` 1.0, of a face without instructions: one zone and nothing in it.
    out.longs(&[0x0001_0000]);
    out.shorts(&[glyphs, most_points, most_contours, 0, 0, 1].map(|n| n as i16));
    out.shorts(&[0; 8]);
    let maxp = out.take();
    out.shorts(&[cell.width]);
    out.shorts(&bearings);
    let hmtx = out.take();
    // `cmap`: one subtable of format 4 with the one stretch of characters and the
    // stretch that ends every such table.
    out.shorts(&[0, 1, 3, 1]);
    out.longs(&[12]);
    out.shorts(&[4, 32, 0, 4, 4, 1, 0]);
    out.shorts(&[LAST as i16, -1, 0, FIRST as i16, -1]);
    out.shorts(&[1i16.wrapping_sub(FIRST as i16), 1, 0, 0]);
    let cmap = out.take();

    assemble(
        0x0001_0000,
        &[
            (u32::from_be_bytes(*b"cmap"), cmap),
            (u32::from_be_bytes(*b"glyf"), glyf),
            (u32::from_be_bytes(*b"head"), head),
            (u32::from_be_bytes(*b"hhea"), hhea),
            (u32::from_be_bytes(*b"hmtx"), hmtx),
            (u32::from_be_bytes(*b"loca"), loca),
            (u32::from_be_bytes(*b"maxp"), maxp),
        ],
    )
}

/// A table while it is written.
#[derive(Default)]
struct Table(Vec<u8>);

impl Table {
    fn shorts(&mut self, values: &[i16]) {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    }

    fn longs(&mut self, values: &[u32]) {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    }

    fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

impl Pen {
    fn width(&self) -> i32 {
        self.cell.width.into()
    }

    fn top(&self) -> i32 {
        self.cell.ascent.into()
    }

    fn bottom(&self) -> i32 {
        -i32::from(self.cell.descent)
    }

    /// The middle of the cell.
    fn middle(&self) -> (i32, i32) {
        (self.width() / 2, (self.top() + self.bottom()) / 2)
    }

    /// Half the thickness of a light line, which every other measure is made of.
    fn half(&self) -> i32 {
        self.width() / 20
    }

    fn character(&mut self, code: u32) {
        match code {
            0x2504..=0x250B => {
                let nth = code - 0x2504;
                self.dashes(if nth < 4 { 3 } else { 4 }, nth & 2 != 0, nth & 1 != 0);
            }
            0x254C..=0x254F => {
                let nth = code - 0x254C;
                self.dashes(2, nth & 2 != 0, nth & 1 != 0);
            }
            // Down and right, down and left, up and left, up and right.
            0x256D => self.arc(1, -1),
            0x256E => self.arc(-1, -1),
            0x256F => self.arc(-1, 1),
            0x2570 => self.arc(1, 1),
            0x2571 => self.diagonal(true),
            0x2572 => self.diagonal(false),
            0x2573 => {
                self.diagonal(true);
                self.diagonal(false);
            }
            0x2580..=0x259F => self.block(code),
            _ => {
                let arms = ARMS.get((code - FIRST) as usize).copied().unwrap_or(0);
                self.arms([0, 2, 4, 6].map(|at| arms >> at & 3));
            }
        }
    }

    /// The lines from the middle to the edges, `weights` to the left, up, to the right
    /// and down.
    fn arms(&mut self, weights: [u8; 4]) {
        let half = self.half();
        let (x, y) = self.middle();
        let to_edge = [x, self.top() - y, self.width() - x, y - self.bottom()];
        for (side, &weight) in weights.iter().enumerate() {
            let (is_across, is_onward) = (side % 2 == 0, side >= 2);
            // What crosses this line: above it or left of it, and below it or right
            // of it, by the way the cell's own coordinates grow.
            let crossing = if is_across {
                [weights[3], weights[1]]
            } else {
                [weights[0], weights[2]]
            };
            let goes_on = weights[(side + 2) % 4] != 0;
            let rails: &[(i32, i32)] = match weight {
                LIGHT => &[(0, 1)],
                HEAVY => &[(0, 2)],
                DOUBLE => &[(-2, 1), (2, 1)],
                _ => &[],
            };
            for &(place, thickness) in rails {
                let from = half * start(place, crossing, goes_on);
                let to = to_edge[side] + half;
                let (low, high) = (half * (place - thickness), half * (place + thickness));
                let sign = if is_across == is_onward { 1 } else { -1 };
                let (from, to) = (sign * from, sign * to);
                if is_across {
                    self.rectangle(x + from, y + low, x + to, y + high);
                } else {
                    self.rectangle(x + low, y + from, x + high, y + to);
                }
            }
        }
    }

    /// `count` dashes of a line through the cell, each three fifths of its share of it.
    fn dashes(&mut self, count: i32, is_down: bool, is_heavy: bool) {
        let half = self.half() * if is_heavy { 2 } else { 1 };
        let (x, y) = self.middle();
        let length = if is_down {
            self.top() - self.bottom()
        } else {
            self.width()
        };
        for nth in 0..count {
            let from = length * (5 * nth + 1) / (5 * count);
            let to = length * (5 * nth + 4) / (5 * count);
            if is_down {
                let top = self.top();
                self.rectangle(x - half, top - to, x + half, top - from);
            } else {
                self.rectangle(from, y - half, to, y + half);
            }
        }
    }

    /// A light line from the middle of the side `right` (1 for the right, -1 for the
    /// left) that turns round a quarter of a circle to the edge `up` (1 for the top, -1
    /// for the bottom).
    fn arc(&mut self, right: i32, up: i32) {
        let half = self.half();
        let (x, y) = self.middle();
        let radius = x.min(self.width() - x);
        // The middle of the circle, which is on the edge the line leaves by.
        let (cx, cy) = (x + right * radius, y + up * radius);
        let quarter = |radius: i32| {
            // From the line that goes up or down to the one that goes to the side, in
            // two curves of 45 degrees: the point between them, and the tangents'.
            let (between, tangent) = (radius * 7_071 / 10_000, radius * 4_142 / 10_000);
            [
                (radius, 0, true),
                (radius, tangent, false),
                (between, between, true),
                (tangent, radius, false),
                (0, radius, true),
            ]
            .map(|(px, py, on)| (cx - right * px, cy - up * py, on))
        };
        let mut contour = quarter(radius + half).to_vec();
        contour.extend(quarter(radius - half).into_iter().rev());
        self.contour(contour);
        let edge = if up > 0 {
            self.top() + half
        } else {
            self.bottom() - half
        };
        self.rectangle(x - half, cy, x + half, edge);
        self.rectangle(cx, y - half, cx + right * half, y + half);
    }

    /// A light line from corner to corner, `rising` to the right or falling.
    fn diagonal(&mut self, rising: bool) {
        let (width, top, bottom) = (self.width(), self.top(), self.bottom());
        // Its thickness along the line of text: a line that rises two for one that it
        // goes to the side is nearly as thick across as it is square to itself.
        let half = self.half() * 9 / 8;
        let (low, high) = if rising { (0, width) } else { (width, 0) };
        self.contour(vec![
            (low - half, bottom, true),
            (high - half, top, true),
            (high + half, top, true),
            (low + half, bottom, true),
        ]);
    }

    /// The block elements: parts of the cell filled, and the three shades.
    fn block(&mut self, code: u32) {
        let (width, top, bottom) = (self.width(), self.top(), self.bottom());
        let height = top - bottom;
        let over = self.half();
        let (x, y) = self.middle();
        let (left, right, above, below) = (-over, width + over, top + over, bottom - over);
        match code {
            0x2580 => self.rectangle(left, y, right, above),
            // One to eight eighths of it, from the bottom.
            0x2581..=0x2588 => {
                let eighths = (code - 0x2580) as i32;
                let to = if eighths == 8 {
                    above
                } else {
                    bottom + height * eighths / 8
                };
                self.rectangle(left, below, right, to);
            }
            // Seven eighths to one, from the left.
            0x2589..=0x258F => {
                let eighths = (0x2590 - code) as i32;
                self.rectangle(left, below, width * eighths / 8, above);
            }
            0x2590 => self.rectangle(x, below, right, above),
            0x2591..=0x2593 => self.shade(code - 0x2590),
            0x2594 => self.rectangle(left, top - height / 8, right, above),
            0x2595 => self.rectangle(width - width / 8, below, right, above),
            // The quarters: upper left, upper right, lower left, lower right.
            _ => {
                let quarters: u8 = match code {
                    0x2596 => 0b0100,
                    0x2597 => 0b1000,
                    0x2598 => 0b0001,
                    0x2599 => 0b1101,
                    0x259A => 0b1001,
                    0x259B => 0b0111,
                    0x259C => 0b1011,
                    0x259D => 0b0010,
                    0x259E => 0b0110,
                    _ => 0b1110,
                };
                for (at, (from, to, low, high)) in [
                    (left, x, y, above),
                    (x, right, y, above),
                    (left, x, below, y),
                    (x, right, below, y),
                ]
                .into_iter()
                .enumerate()
                {
                    if quarters >> at & 1 != 0 {
                        self.rectangle(from, low, to, high);
                    }
                }
            }
        }
    }

    /// `quarters` quarters of the cell filled, in squares an eighth of its width wide.
    fn shade(&mut self, quarters: u32) {
        let (width, top, bottom) = (self.width(), self.top(), self.bottom());
        let columns = 8;
        let rows = (columns * (top - bottom) / width.max(1)).clamp(2, 64) & !1;
        let across = |column: i32| width * column / columns;
        let up = |row: i32| bottom + (top - bottom) * row / rows;
        for row in 0..rows {
            if quarters == 3 && row % 2 == 1 {
                self.rectangle(0, up(row), width, up(row + 1));
                continue;
            }
            // Every other square of every other row, and for half of them those
            // between them too.
            if quarters == 1 && row % 2 == 1 {
                continue;
            }
            for pair in 0..columns / 2 {
                let column = 2 * pair + if quarters == 2 { row % 2 } else { 0 };
                self.rectangle(across(column), up(row), across(column + 1), up(row + 1));
            }
        }
    }

    fn rectangle(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.contour(vec![
            (x0, y0, true),
            (x0, y1, true),
            (x1, y1, true),
            (x1, y0, true),
        ]);
    }

    /// Adds a contour, wound as TrueType has an outer one: clockwise.
    fn contour(&mut self, mut points: Vec<Point>) {
        let next = points.iter().cycle().skip(1);
        let area: i64 = points
            .iter()
            .zip(next)
            .map(|(a, b)| i64::from(a.0) * i64::from(b.1) - i64::from(b.0) * i64::from(a.1))
            .sum();
        if area > 0 {
            points.reverse();
        }
        self.contours.push(points);
    }

    /// Writes the glyph as a simple one of `glyf`, and gives its box.
    fn write(&self, out: &mut Vec<u8>) -> [i16; 4] {
        let points = || self.contours.iter().flatten();
        let short = |n: i32| n.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        let xs = || points().map(|point| point.0);
        let ys = || points().map(|point| point.1);
        let bounds =
            [xs().min(), ys().min(), xs().max(), ys().max()].map(|bound| short(bound.unwrap_or(0)));
        let mut table = Table::default();
        table.shorts(&[self.contours.len() as i16]);
        table.shorts(&bounds);
        let mut end = -1;
        for contour in &self.contours {
            end += contour.len() as i16;
            table.shorts(&[end]);
        }
        // No instructions; and every coordinate a difference of two bytes, which a
        // flag of nothing but "on the curve" says.
        table.shorts(&[0]);
        table.0.extend(points().map(|point| u8::from(point.2)));
        for axis in [xs().collect::<Vec<_>>(), ys().collect()] {
            let mut last = 0;
            for at in axis {
                table.shorts(&[short(at - last)]);
                last = at;
            }
        }
        while table.0.len() % 4 != 0 {
            table.0.push(0);
        }
        out.append(&mut table.0);
        bounds
    }
}

/// Where a line begins that goes from the middle to an edge, counted that way from the
/// middle in half thicknesses: below nought it goes through what is there, to fill the
/// corner that the two make, and above it stops short, at the nearer of two lines.
///
/// `place` is where the line lies beside the middle, which it does not for a single
/// one; `crossing` are the lines that cross it, below or left of it and above or right
/// of it; and `goes_on` is whether there is one on the other side of the middle.
fn start(place: i32, crossing: [u8; 2], goes_on: bool) -> i32 {
    let half = |weight: u8| match weight {
        LIGHT => 1,
        HEAVY => 2,
        _ => 0,
    };
    let [below, above] = crossing;
    if place == 0 {
        return match (below == DOUBLE, above == DOUBLE) {
            (false, false) => -half(below).max(half(above)),
            _ if goes_on => 0,
            // It ends on the nearer of two lines that go through, or has the farther
            // of two that end there for its corner.
            (true, true) => 2,
            _ => -3,
        };
    }
    let (near, far) = if place < 0 {
        (below, above)
    } else {
        (above, below)
    };
    if near == DOUBLE {
        // The two lines of each meet the other's in the corner that is theirs.
        return 1;
    }
    if goes_on {
        return 0;
    }
    match (near, far) {
        (0, DOUBLE) => -3,
        (0, far) => -half(far),
        (near, _) => -half(near),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyf::outline;
    use crate::outline::Segment;
    use crate::sfnt::Sfnt;

    const CELL: Cell = Cell {
        width: 600,
        ascent: 836,
        descent: 364,
    };

    /// Whether the glyph of `ch` has ink at a point, by the winding of its outline
    /// round it.
    fn is_inked(sfnt: &Sfnt<'_>, ch: char, x: f64, y: f64) -> bool {
        let glyph = sfnt.glyph_for_char(ch).expect("the face has it");
        let outline = outline(sfnt, glyph).expect("it has an outline");
        let mut winding = 0;
        let mut at = (0.0, 0.0);
        let mut begun = at;
        let mut edge = |from: (f64, f64), to: (f64, f64)| {
            if (from.1 <= y) != (to.1 <= y) {
                let across = from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0);
                if across > x {
                    winding += if to.1 > from.1 { 1 } else { -1 };
                }
            }
        };
        for segment in &outline.segments {
            match *segment {
                Segment::MoveTo { x, y } => {
                    at = (x, y);
                    begun = at;
                }
                Segment::LineTo { x, y } => {
                    edge(at, (x, y));
                    at = (x, y);
                }
                Segment::QuadTo { cx, cy, x, y } => {
                    let from = at;
                    for step in 1..=16 {
                        let t = f64::from(step) / 16.0;
                        let s = 1.0 - t;
                        let on = |a: f64, b: f64, c: f64| s * s * a + 2.0 * s * t * b + t * t * c;
                        let to = (on(from.0, cx, x), on(from.1, cy, y));
                        edge(at, to);
                        at = to;
                    }
                }
                Segment::Close => edge(at, begun),
                Segment::CurveTo { .. } => panic!("{ch}: a cubic in a TrueType glyph"),
            }
        }
        winding != 0
    }

    /// The face reads, with a glyph for each character and for no other, each as wide
    /// as the cell; and whatever its cell, it is a face.
    #[test]
    fn the_face_has_each_character_and_no_other() {
        let cells = [
            CELL,
            Cell {
                width: 1,
                ascent: 0,
                descent: 0,
            },
            Cell {
                width: i16::MAX,
                ascent: i16::MAX,
                descent: i16::MAX,
            },
            Cell {
                width: 500,
                ascent: 700,
                descent: -200,
            },
        ];
        for cell in cells {
            let program = face(cell);
            let sfnt = Sfnt::parse(&program).expect("it reads");
            assert_eq!(sfnt.units_per_em, UNITS);
            for code in 0x24F0..0x25B0 {
                let ch = char::from_u32(code).expect("a character");
                let glyph = sfnt.glyph_for_char(ch).filter(|&glyph| glyph != 0);
                assert_eq!(glyph.is_some(), is_drawn(ch), "{code:04X}");
                if let Some(glyph) = glyph {
                    assert_eq!(sfnt.advance(glyph), Some(cell.width as u16), "{code:04X}");
                    assert!(outline(&sfnt, glyph).is_some(), "{code:04X}");
                }
            }
        }
    }

    /// **What goes out of one cell goes on in the next**: the boxes and rules that
    /// text is laid out with, each character held to its neighbours on both edges that
    /// they share, all along them.
    #[test]
    fn lines_go_on_from_cell_to_cell() {
        let program = face(CELL);
        let sfnt = Sfnt::parse(&program).expect("it reads");
        let drawings: [&[&str]; 12] = [
            &["┌─┬─┐", "│ │ │", "├─┼─┤", "│ │ │", "└─┴─┘"],
            &["┏━┳━┓", "┃ ┃ ┃", "┣━╋━┫", "┃ ┃ ┃", "┗━┻━┛"],
            &["╔═╦═╗", "║ ║ ║", "╠═╬═╣", "║ ║ ║", "╚═╩═╝"],
            &["╒═╤═╕", "│ │ │", "╞═╪═╡", "│ │ │", "╘═╧═╛"],
            &["╓─╥─╖", "║ ║ ║", "╟─╫─╢", "║ ║ ║", "╙─╨─╜"],
            &["┎─┰─┒", "┃ ┃ ┃", "┠─╂─┨", "┃ ┃ ┃", "┖─┸─┚"],
            &["┍━┯━┑", "│ │ │", "┝━┿━┥", "│ │ │", "┕━┷━┙"],
            &["╭─┬─╮", "│ │ │", "├─┼─┤", "│ │ │", "╰─┴─╯"],
            &["┌╼━╾┐", "╽ ╷ ╽", "┃╶┼╴┃", "╿ ╵ ╿", "└╼━╾┘"],
            &["▗▄▄▖", "▐██▌", "▝▀▀▘"],
            &["▟▙", "▜▛"],
            &["▞▚", "▚▞"],
        ];
        // A part of a cell that is empty is a part of the text's page.
        let inked = |ch: char, x: i32, y: i32| {
            ch != ' ' && is_inked(&sfnt, ch, f64::from(x) + 0.5, f64::from(y) + 0.5)
        };
        for drawing in drawings {
            let rows: Vec<Vec<char>> = drawing.iter().map(|row| row.chars().collect()).collect();
            for (row, line) in rows.iter().enumerate() {
                for (column, &ch) in line.iter().enumerate() {
                    if let Some(&right) = line.get(column + 1) {
                        for y in (-364..836).step_by(7) {
                            let (out, on) = (inked(ch, 599, y), inked(right, 0, y));
                            assert_eq!(out, on, "{ch}{right} at {y}");
                        }
                    }
                    if let Some(&below) = rows.get(row + 1).and_then(|next| next.get(column)) {
                        for x in (0..600).step_by(7) {
                            let (out, on) = (inked(ch, x, -364), inked(below, x, 835));
                            assert_eq!(out, on, "{ch} over {below} at {x}");
                        }
                    }
                }
            }
        }
    }

    /// A character's shape is what its name says, looked at on a grid of its cell: a
    /// letter to a point, `#` for ink.
    #[test]
    fn a_shape_is_what_its_name_says() {
        let program = face(CELL);
        let sfnt = Sfnt::parse(&program).expect("it reads");
        // Points 60 apart across, beginning in the middle of a light line, and up the
        // cell those that the lines of a double one lie on, and the cell's edges.
        let shape = |ch: char| -> String {
            let rows = [835.0, 500.0, 296.0, 235.0, 176.0, 0.0, -363.0];
            let across = [1.0, 121.0, 239.0, 299.0, 361.0, 479.0, 599.0];
            let row = |y: f64| -> String {
                let at = across.iter().map(|&x| is_inked(&sfnt, ch, x, y));
                at.map(|ink| if ink { '#' } else { '.' }).collect()
            };
            rows.map(row).join("/")
        };
        for (ch, name, expected) in [
            (
                '─',
                "light horizontal",
                "......./......./......./#######/......./......./.......",
            ),
            (
                '╌',
                "light double dash",
                "......./......./......./.##.##./......./......./.......",
            ),
            (
                '│',
                "light vertical",
                "...#.../...#.../...#.../...#.../...#.../...#.../...#...",
            ),
            (
                '└',
                "up and right",
                "...#.../...#.../...#.../...####/......./......./.......",
            ),
            (
                '┤',
                "vertical and left",
                "...#.../...#.../...#.../####.../...#.../...#.../...#...",
            ),
            (
                '╴',
                "left",
                "......./......./......./####.../......./......./.......",
            ),
            (
                '═',
                "double horizontal",
                "......./......./#######/......./#######/......./.......",
            ),
            (
                '╔',
                "double down and right",
                "......./......./..#####/..#..../..#.###/..#.#../..#.#..",
            ),
            (
                '╬',
                "double cross",
                "..#.#../..#.#../###.###/......./###.###/..#.#../..#.#..",
            ),
            (
                '╪',
                "single vertical, double across",
                "...#.../...#.../#######/...#.../#######/...#.../...#...",
            ),
            (
                '╫',
                "double vertical, single across",
                "..#.#../..#.#../..#.#../#######/..#.#../..#.#../..#.#..",
            ),
            (
                '╒',
                "single down, double right",
                "......./......./...####/...#.../...####/...#.../...#...",
            ),
            (
                '╙',
                "double up, single right",
                "..#.#../..#.#../..#.#../..#####/......./......./.......",
            ),
            (
                '▀',
                "upper half",
                "#######/#######/#######/......./......./......./.......",
            ),
            (
                '▌',
                "left half",
                "####.../####.../####.../####.../####.../####.../####...",
            ),
            (
                '▚',
                "upper left and lower right",
                "####.../####.../####.../....###/....###/....###/....###",
            ),
            (
                '▕',
                "right eighth",
                "......#/......#/......#/......#/......#/......#/......#",
            ),
            (
                '█',
                "all of it",
                "#######/#######/#######/#######/#######/#######/#######",
            ),
        ] {
            let found = shape(ch);
            assert_eq!(found, expected, "{ch}, {name}");
        }
        // From corner to corner, along the line and beside it.
        for (ch, rises, falls) in [('╱', true, false), ('╲', false, true), ('╳', true, true)]
        {
            for up in (60..1_200).step_by(120) {
                let (x, y) = (f64::from(up) / 2.0, f64::from(up) - 363.0);
                assert_eq!(is_inked(&sfnt, ch, x, y), rises, "{ch}, rising at {up}");
                let down = is_inked(&sfnt, ch, 600.0 - x, y);
                assert_eq!(down, falls, "{ch}, falling at {up}");
                assert!(
                    !is_inked(&sfnt, ch, x + 45.0, y) || falls,
                    "{ch}, beside {up}"
                );
            }
        }
        // The shades are a quarter, a half and three quarters of the cell.
        for (ch, quarters) in [('░', 1), ('▒', 2), ('▓', 3)] {
            let grid = |n: i32, step: f64| (0..n).map(move |at| (f64::from(at) + 0.5) * step);
            let ink = grid(80, 7.5)
                .flat_map(|x| grid(160, 7.5).map(move |y| (x, y - 364.0)))
                .filter(|&(x, y)| is_inked(&sfnt, ch, x, y))
                .count();
            assert_eq!(ink, 80 * 160 * quarters / 4, "{ch}");
        }
    }
}
