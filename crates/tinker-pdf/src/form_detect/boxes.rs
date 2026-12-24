//! What the boxes of a page are for: which are empty, which are a table's cells, and
//! which are to be written in or ticked (`docs/design/form-detection.md`, "Boxes" to
//! "Boxes with their caption in them").

use std::collections::{BTreeMap, BTreeSet};

use super::grounds::{DARK, EDGE};
use super::ink::{covers, differ, luminance, middle, Colour};
use super::net::{by_size, Bound, Part, Sets, IN_LINE};
use super::sweep::{last_holding, nearest, Rect, Way};
use super::text::union;
use super::{Kind, Sheet, Spot};

/// How far apart, in points, two boxes that stand side by side may be: a grid of white
/// boxes on a tinted ground leaves that much of it between them.
const BESIDE: f64 = 4.0;

/// The narrowest and the widest cell of a comb, and the lowest, in points.
pub(super) const COMB_CELL: (f64, f64) = (6.0, 28.0);
const COMB_LOW: f64 = 8.0;

/// The widest cell of a comb, in heights of it.
const COMB_WIDE: f64 = 1.6;

/// How much two sizes that are meant to be one may differ, as a share of them.
pub(super) const ALIKE: f64 = 0.1;

/// How much two gaps of one comb may differ, in points: the cells for a day and those
/// for the month after it stand further apart than the two of a day do.
const COMB_GAP: f64 = 1.0;

/// The least and the greatest side of a square to tick, in points, and how much its
/// sides may differ, as a share of them.
const SQUARE: (f64, f64) = (5.0, 24.0);
const SQUARE_ALIKE: f64 = 0.25;

/// The narrowest and the lowest place for text, in points.
pub(super) const WRITABLE: (f64, f64) = (12.0, 8.0);

/// The share of the page's width and of its height past both of which a box is a frame
/// round the page.
const PAGE_FRAME: f64 = 0.75;

/// The room a text leaves after it on its line, in ems, where that is written in.
const ROOM_AFTER: f64 = 3.0;

/// How much of the white under a caption there may be over it.
const CAPTION_WHITE: f64 = 1.0 / 3.0;

/// The largest a character may be, in heights of a box, and be in it rather than what
/// it is drawn over or stamped with.
const LARGEST: f64 = 1.5;

/// The furthest a text may be over a box and head it, in ems.
pub(super) const OVER_BOX: f64 = 1.2;

/// What a cell has in it.
#[derive(Clone, Debug, Default)]
pub(super) struct Holds {
    /// The smallest cell it is in itself.
    parent: Option<usize>,
    /// Its phrases, in the order they are read.
    pub phrases: Vec<usize>,
    /// The cells that are in no smaller one than it.
    boxes: Vec<usize>,
    /// Whether anything else is in it.
    other: bool,
}

impl Holds {
    fn empty(&self) -> bool {
        self.phrases.is_empty() && self.boxes.is_empty() && !self.other
    }

    fn text(&self) -> bool {
        !self.phrases.is_empty() && self.boxes.is_empty() && !self.other
    }

    /// The one box it holds, where it holds nothing else.
    fn only(&self) -> Option<usize> {
        match self.boxes.as_slice() {
            [only] if self.phrases.is_empty() && !self.other => Some(*only),
            _ => None,
        }
    }
}

/// The middle of a rectangle and the points halfway from it to its corners: what is
/// asked of a thing that takes more than a point.
fn samples(r: Rect) -> [(f64, f64); 5] {
    let point = |x: f64, y: f64| (r.0 + (r.2 - r.0) * x, r.1 + (r.3 - r.1) * y);
    [
        point(0.5, 0.5),
        point(0.25, 0.25),
        point(0.75, 0.25),
        point(0.25, 0.75),
        point(0.75, 0.75),
    ]
}

/// Whether two sizes are one, to within a tenth.
fn alike(a: f64, b: f64) -> bool {
    (a - b).abs() <= ALIKE * a.max(b)
}

/// A colour in 255 steps.
fn bytes(colour: Colour) -> [u8; 3] {
    // Of 0 to 1, so the product is a whole number that fits.
    colour.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub(super) fn width(r: Rect) -> f64 {
    r.2 - r.0
}

pub(super) fn height(r: Rect) -> f64 {
    r.3 - r.1
}

/// The cells next to each, whatever is between them: for every [`Way`], the nearest that
/// stands beside the middle half of its side, and how far off its lines are.
struct Beside([Vec<Option<(usize, f64)>>; 4]);

impl Beside {
    fn next(&self, way: Way, at: usize) -> Option<(usize, f64)> {
        let [before, after, over, under] = &self.0;
        let of = match way {
            Way::Before => before,
            Way::After => after,
            Way::Over => over,
            Way::Under => under,
        };
        of.get(at).copied().flatten()
    }
}

/// The boxes of a page that stand side by side, and what their texts say of the empty
/// ones among them.
struct Grids<'a> {
    sheet: &'a Sheet,
    beside: Beside,
    /// Whether each cell stands in a grid that has text in it.
    texts: Vec<bool>,
    /// The column of each cell and its place in it, and the cells of each, the highest
    /// first.
    column: Vec<(usize, usize)>,
    columns: Vec<Vec<usize>>,
    /// Whether a value stands in each column, and whether its texts and empty boxes take
    /// turns, each text heading the box under it.
    values: Vec<bool>,
    turns: Vec<bool>,
    /// For each cell, the text before it in its row with none but empty ones between, or, where
    /// that has no letter, the nearest before that with one: an amount is of what its row is.
    text_before: Vec<Option<usize>>,
    /// The colour each cell is filled with, or `None` for that of what it stands on.
    fills: Vec<Option<Colour>>,
}

impl<'a> Grids<'a> {
    fn of(sheet: &'a Sheet) -> Grids<'a> {
        let count = sheet.cells.len();
        let mut out = Grids {
            sheet,
            beside: sheet.beside(),
            texts: Vec::new(),
            column: vec![(0, 0); count],
            columns: Vec::new(),
            values: Vec::new(),
            turns: Vec::new(),
            text_before: vec![None; count],
            fills: sheet.fills(),
        };
        let mut sets = Sets::new(count);
        for at in 0..count {
            for way in [Way::Before, Way::After, Way::Over, Way::Under] {
                if let Some(next) = out.next(way, at) {
                    sets.join(at, next);
                }
            }
        }
        let mut with_text = vec![false; count];
        for at in (0..count).filter(|at| sheet.holds_text(*at)) {
            if let Some(slot) = with_text.get_mut(sets.of(at)) {
                *slot = true;
            }
        }
        out.texts = (0..count)
            .map(|at| with_text.get(sets.of(at)).copied().unwrap_or(false))
            .collect();

        // Down the page, each cell after the one over it, and along it, each after the one
        // before it.
        let rect = |at: usize| sheet.cells.get(at).map_or((0.0, 0.0, 0.0, 0.0), |c| c.rect);
        let mut order: Vec<usize> = (0..count).collect();
        crate::sort::by(&mut order, |a, b| rect(*b).3.total_cmp(&rect(*a).3));
        for at in &order {
            let over = out.next(Way::Over, *at).filter(|over| {
                let (a, b) = (rect(*over), rect(*at));
                let near = IN_LINE * sheet.pt;
                (a.0 - b.0).abs() <= near && (a.2 - b.2).abs() <= near
            });
            let column = over
                .and_then(|over| out.column.get(over).map(|(column, _)| *column))
                .filter(|column| {
                    // One goes on under the lowest of its cells alone.
                    let last = out.columns.get(*column).and_then(|cells| cells.last());
                    last.copied() == over
                })
                .unwrap_or(out.columns.len());
            let place = match out.columns.get_mut(column) {
                Some(cells) => {
                    cells.push(*at);
                    cells.len() - 1
                }
                None => {
                    out.columns.push(vec![*at]);
                    0
                }
            };
            if let Some(slot) = out.column.get_mut(*at) {
                *slot = (column, place);
            }
        }
        crate::sort::by(&mut order, |a, b| rect(*a).0.total_cmp(&rect(*b).0));
        for at in order {
            let before = out.next(Way::Before, at);
            let text = before.and_then(|before| {
                let further = out.text_before.get(before).copied().flatten();
                if sheet.holds_text(before) {
                    let further = further.filter(|_| !sheet.has_letters(before));
                    further
                        .filter(|further| sheet.has_letters(*further))
                        .or(Some(before))
                } else {
                    further.filter(|_| sheet.to_fill(before))
                }
            });
            if let Some(slot) = out.text_before.get_mut(at) {
                *slot = text;
            }
        }
        out.turns = out
            .columns
            .iter()
            .map(|cells| out.takes_turns(cells))
            .collect();
        out.values = out
            .columns
            .iter()
            .zip(&out.turns)
            .map(|(cells, turns)| {
                !turns
                    && cells.iter().skip(1).any(|at| {
                        let first = out.next(Way::Before, *at).is_none();
                        sheet.holds_text(*at) && !(first && out.empty(Way::After, *at))
                    })
            })
            .collect();
        out
    }

    /// The cell next to `at` that way, where it stands right beside it.
    fn next(&self, way: Way, at: usize) -> Option<usize> {
        let (next, gap) = self.beside.next(way, at)?;
        (gap <= BESIDE * self.sheet.pt).then_some(next)
    }

    /// Whether the cell right beside `at` that way is there and may be filled in.
    fn empty(&self, way: Way, at: usize) -> bool {
        self.next(way, at)
            .is_some_and(|next| self.sheet.to_fill(next))
    }

    /// Whether the cells at `a` and `b` are filled with one colour, of their own.
    fn filled_alike(&self, a: usize, b: usize) -> bool {
        let fill = |at: usize| self.fills.get(at).copied().flatten();
        matches!((fill(a), fill(b)), (Some(a), Some(b)) if !differ(a, b))
    }

    /// Whether `at`, bounded by nothing but its colour, stands by itself in it.
    fn panel(&self, at: usize) -> bool {
        let ground = |at: usize| {
            let cell = self.sheet.cells.get(at);
            cell.is_some_and(|cell| cell.bound == Bound::Ground)
        };
        let mut beside = [Way::Before, Way::After, Way::Over, Way::Under].into_iter();
        ground(at)
            && !beside.any(|way| {
                self.next(way, at)
                    .is_some_and(|next| ground(next) && self.filled_alike(at, next))
            })
    }

    /// Whether the empty box `at` is there to show the colour it is filled with: one of
    /// its size next to it is filled with another and none with the same, or it is as small
    /// as a square to tick and of the colour of one of `bars`, a chart's.
    fn sample(&self, at: usize, bars: &BTreeSet<[u8; 3]>) -> bool {
        let sheet = self.sheet;
        let (Some(cell), Some(fill)) = (sheet.cells.get(at), self.fills.get(at).copied().flatten())
        else {
            return false;
        };
        // What a chart's colours stand for is said between its squares.
        let square = sheet.kind_of(cell.rect) == Some(Kind::Square);
        if !square && cell.bound != Bound::Ground {
            return false;
        }
        let near = if square {
            f64::INFINITY
        } else {
            BESIDE * sheet.pt
        };
        let mut others = false;
        for way in [Way::Before, Way::After, Way::Over, Way::Under] {
            let next = self.beside.next(way, at).filter(|(_, gap)| *gap <= near);
            let Some((next, _)) = next.filter(|(next, _)| sheet.holds_nothing(*next)) else {
                continue;
            };
            let like = sheet.cells.get(next).is_some_and(|next| {
                alike(width(cell.rect), width(next.rect))
                    && alike(height(cell.rect), height(next.rect))
            });
            match self.fills.get(next).copied().flatten() {
                Some(other) if like && differ(fill, other) => others = true,
                Some(_) if like => {
                    others = false;
                    break;
                }
                _ => {}
            }
        }
        others || (square && bars.contains(&bytes(fill)))
    }

    /// Whether the texts and the empty boxes of a column take turns, beginning with a text,
    /// in rows that are all text or all empty.
    fn takes_turns(&self, cells: &[usize]) -> bool {
        let sheet = self.sheet;
        cells.len() % 2 == 0
            && cells.iter().enumerate().all(|(n, at)| {
                let is = |at: usize| {
                    if n % 2 == 0 {
                        sheet.holds_text(at)
                    } else {
                        sheet.to_fill(at)
                    }
                };
                let mut beside = [Way::Before, Way::After].into_iter();
                is(*at) && beside.all(|way| self.next(way, *at).is_none_or(is))
            })
    }

    /// The cells whose texts name the empty cell `at`, the one before it and the one over
    /// it: none in a grid without text, and `None` where it is one that a table leaves
    /// empty.
    fn names(&self, at: usize) -> Option<Vec<usize>> {
        if !self.texts.get(at).copied().unwrap_or(false) {
            // Lines that cross and end together are the boxes of a table without outer
            // borders where something is written in them, and nothing where it is not.
            let open = self.sheet.cells.get(at).is_none_or(|cell| cell.open);
            return (!open).then(Vec::new);
        }
        let (column, place) = self.column.get(at).copied()?;
        if self.values.get(column).copied()? {
            return None;
        }
        let cells = self.columns.get(column)?;
        let first = cells.first().copied()?;
        let head = if self.turns.get(column).copied()? {
            cells.get(place.checked_sub(1)?).copied()
        } else if self.sheet.holds_text(first) {
            // Followed by an empty box, it says what goes in that.
            (!self.empty(Way::After, first)).then_some(first)
        } else {
            let over = self.next(Way::Over, first);
            over.filter(|over| {
                let width = |at: usize| self.sheet.cells.get(at).map_or(0.0, |c| width(c.rect));
                self.sheet.holds_text(*over)
                    && width(*over) + IN_LINE * self.sheet.pt >= width(first)
            })
        };
        let before = self.text_before.get(at).copied().flatten();
        let names: Vec<usize> = before.into_iter().chain(head).collect();
        (!names.is_empty()).then_some(names)
    }
}

impl Sheet {
    /// The cell each glyph is in, but for one too large to be in it.
    pub(super) fn cells_of_glyphs(&self) -> Vec<Option<usize>> {
        let printed = &self.glyphs.printed;
        let points: Vec<(f64, f64)> = printed.iter().map(|glyph| middle(glyph.rect)).collect();
        let around = printed.iter().zip(self.cell_at(&points));
        let fits = |size: f64, at: &usize| {
            let cell = self.cells.get(*at);
            cell.is_some_and(|cell| size <= LARGEST * height(cell.rect))
        };
        around
            .map(|(glyph, at)| at.filter(|at| fits(glyph.size, at)))
            .collect()
    }

    /// What is in each cell.
    pub(super) fn contents(&self) -> Vec<Holds> {
        let mut out = vec![Holds::default(); self.cells.len()];
        let fill = |out: &mut Vec<Holds>, at: usize| {
            if let Some(holds) = out.get_mut(at) {
                holds.other = true;
            }
        };
        // A box in a box: the smallest that is larger than it.
        let order = by_size(&self.cells);
        let cells = order.iter().filter_map(|at| self.cells.get(*at));
        let rects: Vec<Rect> = cells.map(|cell| cell.rect).collect();
        let queries: Vec<(f64, f64, usize)> = rects
            .iter()
            .enumerate()
            .map(|(rank, rect)| {
                let (x, y) = middle(*rect);
                (x, y, rank)
            })
            .collect();
        for (at, parent) in order.iter().zip(last_holding(&rects, &queries)) {
            let Some(parent) = parent.and_then(|rank| order.get(rank)).copied() else {
                continue;
            };
            if let Some(holds) = out.get_mut(parent) {
                holds.boxes.push(*at);
            }
            if let Some(holds) = out.get_mut(*at) {
                holds.parent = Some(parent);
            }
        }
        for (at, phrase) in self.text.phrases.iter().enumerate() {
            if let Some(holds) = phrase.cell.and_then(|cell| out.get_mut(cell)) {
                holds.phrases.push(at);
            }
        }
        // An image or a mark, wherever any of it is, unless it reaches past the cell on
        // every side.
        let drawn = self.images.iter().chain(&self.ink.marks).chain(&self.bars);
        let drawn: Vec<Rect> = drawn.chain(&self.text.others).copied().collect();
        let points: Vec<(f64, f64)> = drawn.iter().flat_map(|r| samples(*r)).collect();
        for (rect, around) in drawn.iter().zip(self.cell_at(&points).chunks(5)) {
            for at in around.iter().copied().flatten() {
                let cell = self.cells.get(at);
                if !cell.is_some_and(|cell| covers(*rect, cell.outer, 0.0)) {
                    fill(&mut out, at);
                }
            }
        }
        // Lines that meet none of its own.
        let flat = self.ink.flat.iter().zip(&self.flat);
        let flat = flat.map(|(l, part)| (((l.from + l.to) / 2.0, l.at()), *part));
        let upright = self.ink.upright.iter().zip(&self.upright);
        let upright = upright.map(|(l, part)| ((l.at(), (l.from + l.to) / 2.0), *part));
        let written = self.glyphs.lines.iter().map(|written| written.line);
        let written = written.map(|l| (((l.from + l.to) / 2.0, l.at()), Part::Free));
        let free: Vec<(f64, f64)> = flat
            .chain(upright)
            .chain(written)
            .filter(|(_, part)| matches!(part, Part::Free | Part::Tray))
            .map(|(point, _)| point)
            .collect();
        for at in self.cell_at(&free).into_iter().flatten() {
            fill(&mut out, at);
        }
        // A ground too dark to write on.
        let points: Vec<(f64, f64)> = self.cells.iter().flat_map(|c| samples(c.rect)).collect();
        for (at, colours) in self.ink.colours(&points).chunks(5).enumerate() {
            if colours.iter().any(|colour| luminance(*colour) < DARK) {
                fill(&mut out, at);
            }
        }
        for (cell, holds) in self.cells.iter().zip(&mut out) {
            holds.other |= cell.crossed;
        }
        out
    }

    /// The colour each cell is filled with, where that is its bound or not what the page
    /// around it is.
    fn fills(&self) -> Vec<Option<Colour>> {
        let points: Vec<(f64, f64)> = self
            .cells
            .iter()
            .flat_map(|cell| {
                let (x, y) = middle(cell.rect);
                [(x, y), (cell.outer.0 - EDGE * self.pt, y)]
            })
            .collect();
        let colours = self.ink.colours(&points);
        let fills = self.cells.iter().zip(colours.chunks(2));
        let fills = fills.map(|(cell, pair)| match pair {
            [within, without] if cell.bound == Bound::Ground || differ(*within, *without) => {
                Some(*within)
            }
            _ => None,
        });
        fills.collect()
    }

    fn holds_nothing(&self, at: usize) -> bool {
        self.holds.get(at).is_some_and(Holds::empty)
    }

    pub(super) fn holds_text(&self, at: usize) -> bool {
        self.holds.get(at).is_some_and(Holds::text)
    }

    /// Whether what is printed in a cell has a letter in it.
    fn has_letters(&self, at: usize) -> bool {
        let phrases = self.holds.get(at).map(|holds| holds.phrases.iter());
        let phrases = phrases.into_iter().flatten();
        let mut phrases = phrases.filter_map(|at| self.text.phrases.get(*at));
        phrases.any(|phrase| phrase.text.chars().any(char::is_alphabetic))
    }

    /// Whether a cell is empty, or holds nothing but one box that is.
    fn to_fill(&self, at: usize) -> bool {
        let only = self.holds.get(at).and_then(Holds::only);
        self.holds_nothing(only.unwrap_or(at))
    }

    /// What stands next to each cell, of those that are in the same one.
    fn beside(&self) -> Beside {
        let mut out = std::array::from_fn(|_| vec![None; self.cells.len()]);
        let mut within: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
        for (at, holds) in self.holds.iter().enumerate() {
            within.entry(holds.parent).or_default().push(at);
        }
        for of in within.values().filter(|of| of.len() > 1) {
            let cells: Vec<Rect> = of
                .iter()
                .filter_map(|at| self.cells.get(*at))
                .map(|cell| cell.rect)
                .collect();
            for (way, out) in [Way::Before, Way::After, Way::Over, Way::Under]
                .into_iter()
                .zip(&mut out)
            {
                // A neighbour that is a hair out of line stands beside a corner of it, so
                // only the middle half of its side is looked from.
                let askers: Vec<Rect> = cells
                    .iter()
                    .map(|r| {
                        let (w, h) = (width(*r) / 4.0, height(*r) / 4.0);
                        match way {
                            Way::Before | Way::After => (r.0, r.1 + h, r.2, r.3 - h),
                            Way::Over | Way::Under => (r.0 + w, r.1, r.2 - w, r.3),
                        }
                    })
                    .collect();
                let found = nearest(way, &cells, &askers, 0.5 * self.pt);
                for (at, next) in of.iter().zip(found) {
                    let next = next.and_then(|next| of.get(next)).copied();
                    let pair = (self.cells.get(*at), next.and_then(|n| self.cells.get(n)));
                    if let (Some(slot), Some(next), (Some(a), Some(b))) =
                        (out.get_mut(*at), next, pair)
                    {
                        *slot = Some((next, way.gap(a.outer, b.outer)));
                    }
                }
            }
        }
        Beside(out)
    }

    /// The places the page's boxes are.
    pub(super) fn box_spots(&self) -> Vec<Spot> {
        let grids = Grids::of(self);
        let bars: Vec<(f64, f64)> = self.bars.iter().map(|bar| middle(*bar)).collect();
        let bars = self.ink.colours(&bars).into_iter().map(bytes);
        let bars: BTreeSet<[u8; 3]> = crate::sort::set(bars);
        // The empty boxes that are to be filled in, with the cells that name them: one that
        // stands by itself in a box of a grid is named as that is.
        let names: Vec<Option<Vec<usize>>> = (0..self.cells.len())
            .map(|at| {
                let own = self.holds_nothing(at).then(|| grids.names(at)).flatten()?;
                let around = self.holds.get(at)?.parent;
                let around = around.filter(|around| {
                    let holds = self.holds.get(*around);
                    holds.and_then(Holds::only) == Some(at)
                });
                Some(around.and_then(|around| grids.names(around)).unwrap_or(own))
            })
            .collect();
        let mut out = Vec::new();
        let mut used = vec![false; self.cells.len()];
        for run in self.comb_runs(&grids, &names) {
            out.extend(self.comb(&run, &names));
            for at in run {
                if let Some(used) = used.get_mut(at) {
                    *used = true;
                }
            }
        }
        for (at, named) in names.iter().enumerate() {
            let (Some(named), Some(cell)) = (named, self.cells.get(at)) else {
                continue;
            };
            if used.get(at).copied().unwrap_or(false) {
                continue;
            }
            let kind = if cell.ticks.is_empty() {
                self.kind_of(cell.rect)
            } else {
                self.ticked(cell.rect, &cell.ticks)
            };
            let kind = kind.filter(|_| !grids.sample(at, &bars));
            out.extend(kind.map(|kind| Spot {
                kind,
                rect: cell.rect,
                drawn: cell.rect,
                line: false,
                named: named.clone(),
                panel: grids.panel(at),
            }));
        }
        out.extend(self.captioned(&grids));
        out
    }

    /// What an empty box is by its size, or `None` where nothing goes in it.
    fn kind_of(&self, rect: Rect) -> Option<Kind> {
        let (w, h) = (width(rect), height(rect));
        let side = |v: f64| SQUARE.0 * self.pt <= v && v <= SQUARE.1 * self.pt;
        if side(w) && side(h) && (w - h).abs() <= SQUARE_ALIKE * w.max(h) {
            return Some(Kind::Square);
        }
        self.writable(rect).then_some(Kind::Text)
    }

    /// Whether there is room for text in `rect`, and it is no frame round the page.
    fn writable(&self, rect: Rect) -> bool {
        let (w, h) = (width(rect), height(rect));
        let page = (width(self.crop), height(self.crop));
        w >= WRITABLE.0 * self.pt
            && h >= WRITABLE.1 * self.pt
            && !(w > PAGE_FRAME * page.0 && h > PAGE_FRAME * page.1)
    }

    /// Whether a rectangle is a cell a character is written in.
    fn comb_cell(&self, w: f64, h: f64) -> bool {
        COMB_CELL.0 * self.pt <= w
            && w <= COMB_CELL.1 * self.pt
            && h >= COMB_LOW * self.pt
            && w <= COMB_WIDE * h
    }

    /// The comb that `ticks` part a box into.
    fn ticked(&self, rect: Rect, ticks: &[f64]) -> Option<Kind> {
        let cells = ticks.len() + 1;
        let pitch = width(rect) / cells as f64;
        let even = ticks.iter().enumerate().all(|(n, x)| {
            let at = rect.0 + pitch * (n + 1) as f64;
            (x - at).abs() <= ALIKE * pitch
        });
        (even && self.comb_cell(pitch, height(rect)))
            .then(|| u32::try_from(cells).ok().map(Kind::Comb))
            .flatten()
    }

    /// The runs of equal cells that a text is written in letter by letter.
    fn comb_runs(&self, grids: &Grids<'_>, names: &[Option<Vec<usize>>]) -> Vec<Vec<usize>> {
        let cell = |at: usize| self.cells.get(at).filter(|cell| cell.ticks.is_empty());
        let to_fill = |at: usize| names.get(at).is_some_and(Option::is_some);
        let next = |at: usize| {
            let (next, gap) = grids.beside.next(Way::After, at)?;
            let back = grids.beside.next(Way::Before, next)?.0;
            let (a, b) = (cell(at)?.rect, cell(next)?.rect);
            let (w, h) = (width(a), height(a));
            let ground = cell(at)?.bound == Bound::Ground;
            (back == at
                && to_fill(next)
                && (!ground || grids.filled_alike(at, next))
                && gap <= w / 2.0 * (1.0 + ALIKE)
                && alike(w, width(b))
                && alike(h, height(b))
                && (a.1 - b.1).abs() <= ALIKE * h
                && self.comb_cell(w, h)
                && self.comb_cell(width(b), height(b)))
            .then_some((next, gap))
        };
        let nexts: Vec<Option<(usize, f64)>> = (0..self.cells.len())
            .map(|at| to_fill(at).then(|| next(at)).flatten())
            .collect();
        let mut first = vec![true; self.cells.len()];
        for (at, _) in nexts.iter().flatten() {
            if let Some(slot) = first.get_mut(*at) {
                *slot = false;
            }
        }
        let over = self.headings();
        let texts: Vec<Option<String>> =
            (0..self.cells.len()).map(|at| self.cell_text(at)).collect();
        let mut out = Vec::new();
        for start in (0..self.cells.len()).filter(|at| first.get(*at) == Some(&true)) {
            let mut chain = vec![(start, f64::NEG_INFINITY)];
            let mut at = start;
            while let Some((next, gap)) = nexts.get(at).copied().flatten() {
                chain.push((next, gap));
                at = next;
            }
            let gaps = chain.iter().skip(1).map(|(_, gap)| *gap);
            let least = gaps.fold(f64::INFINITY, f64::min);
            let mut runs: Vec<Vec<usize>> = Vec::new();
            for (at, gap) in chain {
                match runs.last_mut() {
                    Some(run) if gap <= least + COMB_GAP * self.pt => run.push(at),
                    _ => runs.push(vec![at]),
                }
            }
            runs.retain(|run| {
                let heads = run.iter().map(|at| {
                    // In a grid it is the text over it that names it, and by itself the one
                    // that stands over it.
                    let before = grids.text_before.get(*at).copied().flatten();
                    let names = names.get(*at).and_then(Option::as_ref)?.iter();
                    match names.copied().rfind(|name| Some(*name) != before) {
                        Some(cell) => texts.get(cell)?.as_deref(),
                        None => over.get(*at).copied().flatten(),
                    }
                });
                // Each under a heading of its own, no two alike, they are no comb.
                let mut seen: BTreeSet<&str> = BTreeSet::new();
                let apart = heads
                    .into_iter()
                    .all(|head| head.is_some_and(|t| seen.insert(t)));
                run.len() > 1 && !apart
            });
            out.extend(runs);
        }
        out
    }

    /// What the phrase over each cell says, close enough to head it and in the middle of
    /// it.
    fn headings(&self) -> Vec<Option<&str>> {
        let phrases: Vec<Rect> = self.text.phrases.iter().map(|p| p.rect).collect();
        let outers: Vec<Rect> = self.cells.iter().map(|cell| cell.outer).collect();
        let found = nearest(Way::Over, &phrases, &outers, 0.1 * self.em);
        let heads = outers.iter().zip(found).map(|(outer, at)| {
            let phrase = self.text.phrases.get(at?)?;
            let (x, _) = middle(phrase.rect);
            let near = Way::Over.gap(*outer, phrase.rect) <= OVER_BOX * self.em;
            (near && outer.0 <= x && x <= outer.2).then_some(phrase.text.as_str())
        });
        heads.collect()
    }

    /// What is printed in a cell, or `None` for nothing.
    pub(super) fn cell_text(&self, at: usize) -> Option<String> {
        let phrases = &self.holds.get(at)?.phrases;
        let texts: Vec<&str> = phrases
            .iter()
            .filter_map(|at| self.text.phrases.get(*at))
            .map(|phrase| phrase.text.as_str())
            .collect();
        (!texts.is_empty()).then(|| texts.join(" "))
    }

    /// The comb that `run` is: its cells each as wide as it is from one to the next.
    fn comb(&self, run: &[usize], names: &[Option<Vec<usize>>]) -> Option<Spot> {
        let (first, last) = (run.first().copied()?, run.last().copied()?);
        let (a, b) = (self.cells.get(first)?.rect, self.cells.get(last)?.rect);
        let all = union([a, b].into_iter())?;
        let pitch = (middle(b).0 - middle(a).0) / (run.len() - 1) as f64;
        let half = pitch / 2.0;
        Some(Spot {
            kind: Kind::Comb(u32::try_from(run.len()).ok()?),
            rect: (middle(a).0 - half, all.1, middle(b).0 + half, all.3),
            drawn: all,
            line: false,
            named: names.get(first)?.clone()?,
            panel: false,
        })
    }

    /// The boxes with their caption in them, and the room it leaves in each.
    fn captioned(&self, grids: &Grids<'_>) -> Vec<Spot> {
        let count = self.cells.len();
        // Those that leave room, and name no empty box after them or under them.
        let rooms: Vec<Option<Rect>> = (0..count)
            .map(|at| {
                let names = grids.empty(Way::After, at) || grids.empty(Way::Under, at);
                (self.holds_text(at) && !names)
                    .then(|| self.room(at))
                    .flatten()
            })
            .collect();
        let roomy = |at: usize| rooms.get(at).is_some_and(Option::is_some);
        let mut rows = Sets::new(count);
        for at in 0..count {
            for next in [Way::Before, Way::After]
                .into_iter()
                .filter_map(|way| grids.next(way, at))
            {
                rows.join(at, next);
            }
        }
        let mut row_full = vec![false; count];
        let texts: Vec<usize> = (0..count).filter(|at| self.holds_text(*at)).collect();
        for at in texts.iter().filter(|at| !roomy(**at)) {
            if let Some(slot) = row_full.get_mut(rows.of(*at)) {
                *slot = true;
            }
        }
        let mut under_full = vec![false; count];
        for cells in &grids.columns {
            let mut full = false;
            for at in cells {
                if let Some(slot) = under_full.get_mut(*at) {
                    *slot = full;
                }
                full |= self.holds_text(*at) && !roomy(*at);
            }
        }
        let mut out = Vec::new();
        for at in texts {
            let full =
                row_full.get(rows.of(at)) == Some(&true) || under_full.get(at) == Some(&true);
            let room = rooms.get(at).copied().flatten().zip(self.cells.get(at));
            if let (Some((rect, cell)), false) = (room, full) {
                out.push(Spot {
                    kind: Kind::Text,
                    rect,
                    drawn: cell.rect,
                    line: false,
                    named: vec![at],
                    panel: false,
                });
            }
        }
        out
    }

    /// The room the text of a box leaves in it to be written in: under a caption at its
    /// top, or after one that asks for what comes after it.
    fn room(&self, at: usize) -> Option<Rect> {
        let cell = self.cells.get(at)?.rect;
        if !self.cells.get(at)?.ticks.is_empty() {
            return None;
        }
        let phrases: Vec<&super::text::Phrase> = self
            .holds
            .get(at)?
            .phrases
            .iter()
            .filter_map(|at| self.text.phrases.get(*at))
            .collect();
        let text = union(phrases.iter().map(|phrase| phrase.rect))?;
        let (over, under) = (cell.3 - text.3, text.1 - cell.1);
        let below = (cell.0, cell.1, cell.2, text.1);
        if over <= CAPTION_WHITE * under && under >= height(text) && self.writable(below) {
            return Some(below);
        }
        let asks = phrases.last().is_some_and(|phrase| phrase.colon());
        let sign = matches!(phrases.as_slice(), [only] if !only.names());
        let room = ROOM_AFTER * self.em;
        let beside = if (asks || sign) && cell.2 - text.2 >= room {
            (text.2, cell.1, cell.2, cell.3)
        } else if sign && text.0 - cell.0 >= room {
            (cell.0, cell.1, text.0, cell.3)
        } else {
            return None;
        };
        self.writable(beside).then_some(beside)
    }
}
