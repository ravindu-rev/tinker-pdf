//! The boxes that a page's grounds make, bounded by nothing but their colour, and the
//! bars of its charts (`docs/design/form-detection.md`, "Boxes").

use super::ink::{covers, differ, luminance, middle, Colour, Ink, Line, LINE_WIDTH};
use super::net::{
    narrowest, raise, runs, smallest_around, Bound, Cell, Nets, Part, IN_LINE, PLACE, SMALLEST,
};
use super::sweep::Rect;

/// How far within and without the edge of a ground its colours are compared, in points:
/// two grounds are seldom closer than twice this and still apart.
pub(super) const EDGE: f64 = 0.3;

/// The luminance of the lightest ground that is too dark to write on.
pub(super) const DARK: f64 = 0.6;

impl Nets {
    /// Adds the boxes that the grounds of `ink` are to the cells, but for `bars`, those of a
    /// chart: parted by the lines that run across them, into no more than `slots`, which
    /// those there are are taken from.
    pub fn add_grounds(
        &mut self,
        ink: &Ink,
        bars: &[bool],
        crop: Rect,
        slots: &mut usize,
        pt: f64,
    ) {
        let grounds = self.parted(ink, seen(ink, bars, crop, pt), slots, pt);
        // One that lines bound is that box, and closes it where a side of it is not drawn.
        let middles: Vec<(f64, f64)> = grounds.iter().map(|ground| middle(ground.rect)).collect();
        let around = smallest_around(&self.cells, &middles);
        let near = LINE_WIDTH * pt;
        let same = |a: Rect, b: Rect| covers(a, b, near) && covers(b, a, near);
        for (ground, at) in grounds.into_iter().zip(around) {
            match at.and_then(|at| self.cells.get_mut(at)) {
                Some(cell) if same(cell.rect, ground.rect) || same(cell.outer, ground.rect) => {
                    cell.open = false;
                }
                _ => self.cells.push(ground),
            }
        }
        edges(ink, &self.cells, &mut self.flat, &mut self.upright, pt);
    }

    /// `grounds` parted by the upright lines that run across them from their foot to their
    /// head, and with those by the flat ones from side to side: by themselves flat ones are
    /// lines on a panel. An upright one that ends within a part of one is a tick of it.
    fn parted(&mut self, ink: &Ink, grounds: Vec<Cell>, slots: &mut usize, pt: f64) -> Vec<Cell> {
        let near = IN_LINE * pt;
        let across =
            |line: &Line, from: f64, to: f64| line.from <= from + near && line.to >= to - near;
        let within = lines_within(ink, &grounds, near);
        let mut out = Vec::with_capacity(grounds.len());
        for (cell, (flat, upright)) in grounds.into_iter().zip(within) {
            let r = cell.rect;
            let (columns, ticks): (Vec<_>, Vec<_>) = upright
                .into_iter()
                .partition(|(_, line)| across(line, r.1, r.3));
            let mut rows = flat;
            rows.retain(|(_, line)| !columns.is_empty() && across(line, r.0, r.2));
            let count = (columns.len() + 1).saturating_mul(rows.len() + 1);
            let Some(rest) = slots.checked_sub(count) else {
                self.too_large = true;
                continue;
            };
            *slots = rest;
            for (at, _) in &columns {
                raise(&mut self.upright, *at, Part::Side);
            }
            for (at, _) in &rows {
                raise(&mut self.flat, *at, Part::Side);
            }
            let (columns, rows) = (between(r.0, r.2, columns), between(r.1, r.3, rows));
            let mut parts: Vec<Cell> = Vec::with_capacity(count);
            for (y0, y1) in &rows {
                let row = columns.iter().map(|(x0, x1)| (*x0, *y0, *x1, *y1));
                parts.extend(row.map(|rect| Cell::plain(rect, Bound::Ground)));
            }
            for (at, tick) in ticks {
                let (x, y) = (tick.at(), (tick.from + tick.to) / 2.0);
                let column = columns.partition_point(|(_, to)| *to < x);
                let row = rows.partition_point(|(_, to)| *to < y);
                let part = parts.get_mut(row * columns.len() + column);
                let Some(part) = part.filter(|part| {
                    tick.from <= part.rect.1 + near || tick.to >= part.rect.3 - near
                }) else {
                    continue;
                };
                raise(&mut self.upright, at, Part::Within);
                let last = part.ticks.last();
                if last.is_none_or(|last| x - last > PLACE * pt) {
                    part.ticks.push(x);
                }
            }
            parts.retain(|part| narrowest(part.rect) >= SMALLEST * pt);
            out.append(&mut parts);
        }
        out
    }
}

/// Lines, each with its place among the page's along its axis.
type Placed = Vec<(usize, Line)>;

/// The flat and the upright lines of `ink` in each of `grounds`, no nearer than `near` to
/// the sides they run along, and in their order across their axis.
fn lines_within(ink: &Ink, grounds: &[Cell], near: f64) -> Vec<(Placed, Placed)> {
    let mut out: Vec<(Placed, Placed)> = vec![Default::default(); grounds.len()];
    for upright in [false, true] {
        let lines = if upright { &ink.upright } else { &ink.flat };
        let middles = lines.iter().map(|line| {
            let along = (line.from + line.to) / 2.0;
            if upright {
                (line.at(), along)
            } else {
                (along, line.at())
            }
        });
        let around = smallest_around(grounds, &middles.collect::<Vec<_>>());
        for ((at, line), ground) in lines.iter().enumerate().zip(around) {
            let Some(r) = ground
                .and_then(|ground| grounds.get(ground))
                .map(|c| c.rect)
            else {
                continue;
            };
            let (lo, hi) = if upright { (r.0, r.2) } else { (r.1, r.3) };
            if line.at() <= lo + near || line.at() >= hi - near {
                continue;
            }
            if let Some((flats, uprights)) = ground.and_then(|ground| out.get_mut(ground)) {
                if upright { uprights } else { flats }.push((at, *line));
            }
        }
    }
    for (flats, uprights) in &mut out {
        for lines in [flats, uprights] {
            crate::sort::by(lines, |(_, a), (_, b)| a.at().total_cmp(&b.at()));
        }
    }
    out
}

/// What `lines`, one after the other between `lo` and `hi`, leave of the way from one to
/// the other.
fn between(lo: f64, hi: f64, lines: Placed) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(lines.len() + 1);
    let mut from = lo;
    for (_, line) in lines {
        out.push((from, line.lo));
        from = line.hi;
    }
    out.push((from, hi));
    out
}

/// The grounds of `ink` that are boxes by themselves: light enough to write on, seen
/// on all four sides within `crop`, and not among `bars`, a chart's.
fn seen(ink: &Ink, bars: &[bool], crop: Rect, pt: f64) -> Vec<Cell> {
    let light: Vec<usize> = ink
        .grounds
        .iter()
        .enumerate()
        .filter(|(at, ground)| {
            narrowest(ground.rect) >= SMALLEST * pt
                && luminance(ground.colour) >= DARK
                && !bars.get(*at).copied().unwrap_or(false)
        })
        .map(|(at, _)| at)
        .collect();
    // Two points along each side, each asked just within it and just without.
    let edge = EDGE * pt;
    let mut points = Vec::with_capacity(light.len() * 16);
    for r in light.iter().filter_map(|at| ink.grounds.get(*at)) {
        let r = r.rect;
        for share in [0.25, 0.75] {
            let (x, y) = (r.0 + (r.2 - r.0) * share, r.1 + (r.3 - r.1) * share);
            points.extend([
                ((r.0 + edge, y), (r.0 - edge, y)),
                ((r.2 - edge, y), (r.2 + edge, y)),
                ((x, r.1 + edge), (x, r.1 - edge)),
                ((x, r.3 - edge), (x, r.3 + edge)),
            ]);
        }
    }
    let flat: Vec<(f64, f64)> = points.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let colours = ink.colours(&flat);
    let on_page = |(x, y): (f64, f64)| crop.0 < x && x < crop.2 && crop.1 < y && y < crop.3;
    let mut out: Vec<Cell> = Vec::new();
    for (n, at) in light.iter().enumerate() {
        let Some(ground) = ink.grounds.get(*at) else {
            continue;
        };
        let samples = points.iter().zip(colours.chunks_exact(2));
        let shows = samples.skip(n * 8).take(8).all(|((_, outside), pair)| {
            let [within, without] = pair else {
                return false;
            };
            let same: (Colour, Colour) = (*within, *without);
            on_page(*outside) && !differ(same.0, ground.colour) && differ(same.1, ground.colour)
        });
        if shows {
            out.push(Cell::plain(ground.rect, Bound::Ground));
        }
    }
    out
}

/// Says of the lines along a side of a ground in `cells` that they are a side of it, as
/// the one under a field on a tinted strip is.
fn edges(ink: &Ink, cells: &[Cell], flat: &mut [Part], upright: &mut [Part], pt: f64) {
    let near = IN_LINE * pt;
    for (lines, parts, across) in [(&ink.flat, flat, false), (&ink.upright, upright, true)] {
        // Each is looked for from both sides of it: it may lie on either side of the edge.
        let turn = |(x, y): (f64, f64)| if across { (y, x) } else { (x, y) };
        let points: Vec<(f64, f64)> = lines
            .iter()
            .flat_map(|line| {
                let along = (line.from + line.to) / 2.0;
                [line.at() - near / 2.0, line.at() + near / 2.0].map(|at| turn((along, at)))
            })
            .collect();
        let around = smallest_around(cells, &points);
        for ((line, part), around) in lines.iter().zip(parts).zip(around.chunks(2)) {
            let along = around.iter().flatten().any(|at| {
                cells.get(*at).is_some_and(|cell| {
                    let r = cell.rect;
                    let (from, to, lo, hi) = if across {
                        (r.1, r.3, r.0, r.2)
                    } else {
                        (r.0, r.2, r.1, r.3)
                    };
                    let on = |edge: f64| (line.at() - edge).abs() <= near;
                    cell.bound == Bound::Ground
                        && line.from >= from - near
                        && line.to <= to + near
                        && (on(lo) || on(hi))
                })
            });
            if along {
                *part = Part::Side;
            }
        }
    }
}

/// Which grounds are the bars of a chart: two or more as thick as each other that begin
/// side by side on one foot, or on one drawn line, and end at different distances from
/// it.
pub(super) fn bars(ink: &Ink, pt: f64) -> Vec<bool> {
    let mut out = vec![false; ink.grounds.len()];
    /// A ground as a bar that stands on one of its sides.
    #[derive(Clone, Copy)]
    struct Bar {
        at: usize,
        foot: f64,
        thick: f64,
        end: f64,
        /// Its middle across its length.
        middle: f64,
    }
    let near = IN_LINE * pt;
    for side in 0..3 {
        let mut bars: Vec<Bar> = ink
            .grounds
            .iter()
            .enumerate()
            .map(|(at, ground)| {
                let r = ground.rect;
                let (foot, end) = [(r.1, r.3), (r.0, r.2), (-r.2, -r.0)][side];
                let (lo, hi) = if side == 0 { (r.0, r.2) } else { (r.1, r.3) };
                Bar {
                    at,
                    foot,
                    thick: hi - lo,
                    end,
                    middle: (lo + hi) / 2.0,
                }
            })
            .collect();
        // Those on its side stand on a line that is drawn: the boxes of a form begin
        // together too.
        if side > 0 {
            bars.retain(|bar| {
                let foot = if side == 1 { bar.foot } else { -bar.foot };
                let from = ink
                    .upright
                    .partition_point(|line| line.lo < foot - near - LINE_WIDTH * pt);
                let lines = ink.upright.get(from..).unwrap_or_default().iter();
                lines.take_while(|line| line.lo <= foot + near).any(|line| {
                    line.hi >= foot - near && line.from <= bar.middle && bar.middle <= line.to
                })
            });
        }
        crate::sort::by(&mut bars, |a, b| {
            a.foot.total_cmp(&b.foot).then(a.at.cmp(&b.at))
        });
        for row in runs(&bars, |first, bar| bar.foot - first.foot <= PLACE * pt) {
            let mut row = row.to_vec();
            crate::sort::by(&mut row, |a, b| {
                a.thick.total_cmp(&b.thick).then(a.at.cmp(&b.at))
            });
            for alike in runs(&row, |first, bar| bar.thick <= first.thick * 1.1) {
                let ends = alike.iter().map(|bar| bar.end);
                let (low, high) = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), end| {
                    (a.min(end), b.max(end))
                });
                let apart = alike.iter().any(|bar| {
                    alike
                        .first()
                        .is_some_and(|first| (bar.middle - first.middle).abs() >= first.thick)
                });
                if high - low > near && apart {
                    for bar in alike {
                        if let Some(slot) = out.get_mut(bar.at) {
                            *slot = true;
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::ink::Ground;
    use super::super::net::nets;
    use super::*;

    fn line(from: f64, to: f64, at: f64) -> Line {
        Line {
            from,
            to,
            lo: at - 0.25,
            hi: at + 0.25,
        }
    }

    /// A strip that upright lines run across is a box between each two of them, with flat
    /// ones as well a grid, and with flat ones alone a panel with lines on it; one that
    /// stands on its foot is a tick.
    #[test]
    fn lines_across_a_ground_part_it() {
        let crop = (-50.0, -50.0, 200.0, 100.0);
        let cells = |flat: &[Line], upright: &[Line]| {
            let ink = Ink {
                flat: flat.to_vec(),
                upright: upright.to_vec(),
                grounds: vec![Ground::new((0.0, 0.0, 90.0, 40.0), [0.8, 0.9, 1.0])],
                ..Ink::default()
            };
            let mut slots = 1 << 20;
            let mut read = nets(&ink, 1.0, &mut slots);
            read.add_grounds(&ink, &[false], crop, &mut slots, 1.0);
            let cells = read.cells.iter().map(|c| (c.rect, c.ticks.clone()));
            let mut cells: Vec<(Rect, Vec<f64>)> = cells.collect();
            cells.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("numbers"));
            (cells, read.flat)
        };
        let columns = [line(0.0, 40.0, 30.0), line(0.0, 40.0, 60.0)];
        let (parted, _) = cells(&[], &columns);
        let rects: Vec<Rect> = parted.iter().map(|(rect, _)| *rect).collect();
        assert_eq!(
            rects,
            [
                (0.0, 0.0, 29.75, 40.0),
                (30.25, 0.0, 59.75, 40.0),
                (60.25, 0.0, 90.0, 40.0),
            ]
        );
        let row = [line(0.0, 90.0, 20.0)];
        let (parted, flat) = cells(&row, &columns[..1]);
        let rects: Vec<Rect> = parted.iter().map(|(rect, _)| *rect).collect();
        assert_eq!(
            rects,
            [
                (0.0, 0.0, 29.75, 19.75),
                (0.0, 20.25, 29.75, 40.0),
                (30.25, 0.0, 90.0, 19.75),
                (30.25, 20.25, 90.0, 40.0),
            ]
        );
        assert_eq!(flat, [Part::Side]);
        let whole = ((0.0, 0.0, 90.0, 40.0), Vec::new());
        assert_eq!(cells(&row, &[]), (vec![whole], vec![Part::Free]));
        let ticks = [line(0.0, 6.0, 30.0), line(0.0, 6.0, 60.0)];
        let ticked = ((0.0, 0.0, 90.0, 40.0), vec![30.0, 60.0]);
        assert_eq!(cells(&[], &ticks).0, [ticked]);
    }

    #[test]
    fn grounds_that_stand_on_one_foot_at_different_heights_are_bars() {
        let ground = |rect| Ground::new(rect, [0.8, 0.9, 1.0]);
        let chart = Ink {
            grounds: vec![
                ground((10.0, 0.0, 30.0, 50.0)),
                ground((40.0, 0.0, 60.0, 90.0)),
                ground((70.0, 0.0, 90.0, 20.0)),
            ],
            ..Ink::default()
        };
        assert_eq!(bars(&chart, 1.0), [true; 3]);
        // Boxes in a row are as high as each other.
        let row = Ink {
            grounds: vec![
                ground((10.0, 0.0, 30.0, 20.0)),
                ground((40.0, 0.0, 60.0, 20.0)),
            ],
            ..Ink::default()
        };
        assert_eq!(bars(&row, 1.0), [false; 2]);
        // Boxes in a column begin together, and only on a drawn line are they bars.
        let mut column = Ink {
            grounds: vec![
                ground((10.0, 0.0, 30.0, 20.0)),
                ground((10.0, 30.0, 90.0, 50.0)),
            ],
            ..Ink::default()
        };
        assert_eq!(bars(&column, 1.0), [false; 2]);
        column.upright = vec![line(0.0, 60.0, 9.5)];
        assert_eq!(bars(&column, 1.0), [true; 2]);
    }
}
