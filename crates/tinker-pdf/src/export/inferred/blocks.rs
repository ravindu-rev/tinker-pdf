//! What pages hold, written as blocks.
//!
//! The lines that stand on a row are read along it as one ([`Row`]), and every row
//! of the document says how it is set ([`Setting`]) before any is written, since it
//! is the document that says which rows start a paragraph, how large its text is and
//! how its lists are set ([`Measure`]). What each page holds after that is read as
//! one text, from the first to the last: its paragraphs, which a column's foot cuts
//! as no more than a row's end does, its headings, and its lists.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::super::classify::lists::{self, Node};
use super::super::classify::paragraphs::{Measure, Start};
use super::super::classify::{
    self, ends_a_sentence, is_bullet_by_face, is_in_parts, Body, Letters, Mark, MarkKind, Opens,
    Setting,
};
use super::super::marks;
use super::super::text::{Atom, Composed, Composer, Drawn, DROPPED};
use super::super::{number_items, ExportBlock, ExportCell, ExportImage, ExportItem};
use super::{middle, share_a_row, standing, union, Bounds, Frame, Line, Sheets, Table, Text, Unit};
use crate::compare::read::no_space_between;

/// How wide the first word of a row is taken to be, in ems, of a script that sets
/// no spaces: a line may be broken after any of its characters but the few that
/// open or close something.
const UNSPACED_WORD: f64 = 2.0;

/// How far from a picture the rows after it start at most, in ems, where none of them
/// is set in.
const SET_OFF: f64 = 2.0;

/// How many of its last rows say how the end of a paragraph is set.
const LAST: usize = 8;

/// The lines that stand on one row, read along it.
#[derive(Debug)]
struct Row {
    page: u32,
    atoms: Vec<Atom>,
    /// How many of them are the mark it opens with.
    mark: usize,
    /// The mark an artifact scope draws before it, and where.
    label: Option<(String, Bounds)>,
    bounds: Bounds,
    /// Which way it runs, and from its foot to its top, up from that.
    along: (f64, f64),
    rise: (f64, f64),
    /// The size of the line that says the most of it, and how that is set.
    size: f64,
    letters: Letters,
    rtl: bool,
    /// Whether it is a formula set apart from the text.
    apart: bool,
    /// The blocks of the order its first and its last line are in, and the blocks
    /// of the page's text those are.
    blocks: (usize, usize),
    from: (usize, usize),
    /// [`Setting::flow`] and [`Setting::edge`].
    flow: usize,
    edge: usize,
    /// What stands where it would have started, by a number: a picture, a table or
    /// the letter a paragraph above it opens with; and where that ends.
    after: Option<(usize, f64)>,
}

impl Row {
    /// Whether `below`, read after this in one flow, is in one block with it: the
    /// order's, or but for a note, which the order cuts from the one before it, the
    /// page's, which the order cuts for the size of an exponent or for a turned line
    /// drawn between.
    fn is_in_one(&self, below: &Row, note: bool) -> bool {
        self.blocks.1 == below.blocks.0 || !note && self.from.1 == below.from.0
    }

    /// Whether what `bounds` enclose stands between this and `below`: over or
    /// under one of them, and on neither.
    fn parted_from(&self, below: &Row, bounds: Bounds) -> bool {
        let over = |row: &Row| row.bounds.0 < bounds.2 && bounds.0 < row.bounds.2;
        let on = |row: &Row| share_a_row(row.bounds, bounds);
        !(on(self) || on(below)) && (over(self) || over(below))
    }
}

/// A part of what a page or a cell holds.
pub(super) enum Part {
    Rows(Run),
    Table(Frame),
}

/// Rows of one flow, each in one block with the one before it, and what stands
/// among them.
pub(super) struct Run {
    /// Their places among the document's.
    rows: Range<usize>,
    /// Whether they are of the notes under the text.
    note: bool,
    /// Each by the row it stands before.
    among: Vec<(usize, Among)>,
}

enum Among {
    /// An image, in [`Drawn::images`].
    Image(usize),
    /// The rows of a block no order was found for.
    Rows(Range<usize>),
}

/// Blocks of text one flow of a page holds one after another, and what stands
/// among them.
#[derive(Default)]
struct Held {
    texts: Vec<Text>,
    /// Blocks no order was found for, and images, each by how many of `texts`
    /// are before it.
    among: Vec<(usize, Text)>,
    images: Vec<(usize, usize)>,
}

/// The rows of the pages as they are gathered.
struct Rows<'a> {
    drawn: &'a Drawn,
    lines: &'a mut Vec<Line>,
    rows: Vec<Row>,
    /// How many flows and edges there are ([`Setting::flow`]).
    flows: usize,
    /// The flows in cells of tables, each with its cell.
    cells: BTreeMap<usize, Bounds>,
}

impl Rows<'_> {
    fn number(&mut self) -> usize {
        self.flows += 1;
        self.flows
    }

    /// `units`, what the page `page` or a `cell` on it holds, as the parts of a text.
    fn parts(&mut self, page: u32, units: Vec<Unit>, cell: Option<Bounds>) -> Vec<Part> {
        let first = self.rows.len();
        let mut flows = BTreeMap::new();
        let mut held = Held::default();
        let mut out = Vec::new();
        for unit in units {
            match unit {
                Unit::Text(text) if text.among => held.among.push((held.texts.len(), text)),
                Unit::Text(text) => {
                    if held.texts.last().is_some_and(|last| last.flow != text.flow) {
                        self.end(page, &mut held, &mut flows, &mut out);
                    }
                    held.texts.push(text);
                }
                Unit::Image(at) => held.images.push((held.texts.len(), at)),
                Unit::Table(frame) => {
                    self.end(page, &mut held, &mut flows, &mut out);
                    out.push(Part::Table(frame));
                }
            }
        }
        self.end(page, &mut held, &mut flows, &mut out);
        self.stand_beside(first, &out);
        if let Some(cell) = cell {
            self.cells
                .extend(flows.into_values().map(|flow| (flow, cell)));
        }
        out
    }

    /// Puts what is `held` in `out`: its rows, cut where the page has them in two
    /// blocks or an image stands between.
    fn end(
        &mut self,
        page: u32,
        held: &mut Held,
        flows: &mut BTreeMap<(bool, usize, Option<usize>), usize>,
        out: &mut Vec<Part>,
    ) {
        let held = std::mem::take(held);
        let mut among = Vec::with_capacity(held.among.len());
        for (before, text) in &held.among {
            let rows = self.rows_of(page, std::slice::from_ref(text));
            let (first, flow) = (self.rows.len(), self.number());
            self.rows.extend(rows.into_iter().map(|row| row.of(flow)));
            among.push((*before, first..self.rows.len()));
        }
        let mut among = among.into_iter().peekable();
        let of = held
            .texts
            .first()
            .map_or((false, 0, None), |text| text.flow);
        let flow = match flows.get(&of) {
            Some(flow) => *flow,
            None => self.number(),
        };
        flows.insert(of, flow);

        let rows = self.rows_of(page, &held.texts);
        let mut images = self.images_among(&held, &rows).into_iter().peekable();
        let mut open: Option<Run> = None;
        for (at, row) in rows.into_iter().enumerate() {
            let mut here: Vec<Among> = Vec::new();
            let mut parted = false;
            let above = self.rows.last().filter(|_| open.is_some());
            while let Some((_, image)) = images.next_if(|(before, _)| *before <= at) {
                let bounds = self.drawn.bounds(Atom::Image(image));
                let parts =
                    |above: &Row| bounds.is_some_and(|bounds| above.parted_from(&row, bounds));
                parted |= above.is_some_and(parts);
                here.push(Among::Image(image));
            }
            while let Some((_, rows)) = among.next_if(|(before, _)| *before <= row.blocks.0) {
                here.push(Among::Rows(rows));
            }
            if parted || !above.is_some_and(|above| above.is_in_one(&row, of.0)) {
                out.extend(open.take().map(Part::Rows));
            }
            let at = self.rows.len();
            let run = open.get_or_insert_with(|| Run {
                rows: at..at,
                note: of.0,
                among: Vec::new(),
            });
            run.rows.end = at + 1;
            run.among.extend(here.into_iter().map(|what| (at, what)));
            self.rows.push(row.of(flow));
        }
        let at = self.rows.len();
        let left = images.map(|(_, image)| Among::Image(image));
        let left = left.chain(among.map(|(_, rows)| Among::Rows(rows)));
        let mut left = left.map(|what| (at, what)).peekable();
        if left.peek().is_some() {
            let run = open.get_or_insert_with(|| Run {
                rows: at..at,
                note: of.0,
                among: Vec::new(),
            });
            run.among.extend(left);
        }
        out.extend(open.map(Part::Rows));
    }

    /// Says of the rows from `first` on, those of `parts`, which stand beside an image
    /// or a table of those, or beside a letter that stands over more than its own row:
    /// at the end of the row they have an edge of their own, which they are filled to,
    /// and at its start they start after it ([`Row::after`]).
    fn stand_beside(&mut self, first: usize, parts: &[Part]) {
        let own = self.rows.get(first..).unwrap_or_default();
        // Each with the row it is of.
        let mut things: Vec<(Option<usize>, Bounds)> = Vec::new();
        for part in parts {
            match part {
                Part::Table((_, bits)) => {
                    let [x0, y0, x1, y1] = bits.map(f64::from_bits);
                    things.push((None, (x0, y0, x1, y1)));
                }
                Part::Rows(run) => {
                    let images = run.among.iter().filter_map(|(_, what)| match what {
                        Among::Image(at) => self.drawn.bounds(Atom::Image(*at)),
                        Among::Rows(_) => None,
                    });
                    things.extend(images.map(|bounds| (None, bounds)));
                }
            }
        }
        for (at, row) in own.iter().enumerate() {
            let letter = row.atoms.first().and_then(|atom| self.drawn.bounds(*atom));
            let letter = letter.filter(|bounds| bounds.3 - bounds.1 >= DROPPED * row.size);
            things.extend(letter.map(|bounds| (Some(at), bounds)));
        }
        if things.is_empty() || own.is_empty() {
            return;
        }
        // A row is beside what its top or its foot is: a tenth of it is no part of it.
        let across = |share: f64| {
            let asks = own.iter().map(|row| {
                let ((x0, y0, x1, y1), across) = (row.bounds, row.along == (1.0, 0.0));
                let y = y0 + share * (y1 - y0);
                across.then_some((x0, y, x1, y))
            });
            asks.collect::<Vec<Option<Bounds>>>()
        };
        let (top, foot) = (across(0.9), across(0.1));
        let bounds: Vec<Bounds> = things.iter().map(|(_, bounds)| *bounds).collect();
        let beside = |end: bool| {
            let fits = |at: usize, thing: usize, _: f64, right: bool| {
                let (Some(row), Some((of, bounds))) = (own.get(at), things.get(thing)) else {
                    return false;
                };
                let lap = row.bounds.2.min(bounds.2) - row.bounds.0.max(bounds.0);
                // One of a row's own letters stands beside others.
                let others = of.is_none_or(|own| !end && own != at);
                others && lap <= 0.1 * row.size && (row.rtl != right) == end
            };
            let top = standing(&top, &bounds, fits).into_iter();
            let both = top.zip(standing(&foot, &bounds, fits));
            both.map(|(top, foot)| top.or(foot)).collect::<Vec<_>>()
        };
        let (edges, starts, count) = (beside(true), beside(false), own.len());
        let mut numbers: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for (at, thing) in edges.into_iter().chain(starts).enumerate() {
            let (at, is_edge) = (at % count, at < count);
            let flow = self.rows.get(first + at).map(|row| row.flow);
            let (Some(thing), Some(flow)) = (thing, flow) else {
                continue;
            };
            let number = match numbers.get(&(flow, thing)) {
                Some(number) => *number,
                None => self.number(),
            };
            numbers.insert((flow, thing), number);
            let Some(row) = self.rows.get_mut(first + at) else {
                continue;
            };
            if is_edge {
                row.edge = number;
            } else if let Some(bounds) = bounds.get(thing) {
                let end = if row.rtl { -bounds.0 } else { bounds.2 };
                row.after = Some((number, end));
            }
        }
    }

    /// The images of `held`, each by the row of `rows` it stands before: the
    /// first of the block after it, or, of the block whose lines stand round it,
    /// the first whose middle is under its own.
    fn images_among(&self, held: &Held, rows: &[Row]) -> Vec<(usize, usize)> {
        let first = |block: usize| rows.partition_point(|row| row.blocks.0 < block);
        let images = held.images.iter();
        let mut out: Vec<(usize, usize)> = images
            .map(|(before, image)| (first(*before), *image))
            .collect();
        for (block, text) in held.texts.iter().enumerate() {
            if text.images.is_empty() {
                continue;
            }
            let from = rows.partition_point(|row| row.blocks.1 < block);
            let to = rows.partition_point(|row| row.blocks.0 <= block);
            let own = rows.get(from..to).unwrap_or_default();
            for image in &text.images {
                let bounds = self.drawn.bounds(Atom::Image(*image)).unwrap_or_default();
                let above = |row: &Row| middle(row.bounds).1 > middle(bounds).1;
                out.push((from + own.partition_point(above), *image));
            }
        }
        crate::sort::by_key(&mut out, |(before, _)| *before);
        out
    }

    /// The lines of `texts`, blocks of one flow, as the rows they stand on: a
    /// line is on the row of the ones before it where it shares a row with the
    /// one of them that says the most.
    fn rows_of(&mut self, page: u32, texts: &[Text]) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut open: Vec<(usize, Line)> = Vec::new();
        // Which of the open lines says the most.
        let mut most = 0usize;
        for (block, text) in texts.iter().enumerate() {
            for at in text.lines.clone() {
                let Some(line) = self.lines.get_mut(at) else {
                    continue;
                };
                if line.atoms.is_empty() && line.beside.is_empty() {
                    continue;
                }
                let line = line.take();
                match open.get(most).filter(|(_, main)| main.shares_row(&line)) {
                    Some((_, main)) if line.letters > main.letters => most = open.len(),
                    Some(_) => {}
                    None => {
                        rows.extend(self.row(page, std::mem::take(&mut open), most, texts));
                        most = 0;
                    }
                }
                open.push((block, line));
            }
        }
        rows.extend(self.row(page, open, most, texts));
        rows
    }

    /// `lines`, which stand on one row, as it: the one that says the `most` of
    /// it, with the others where they stand along it.
    fn row(
        &self,
        page: u32,
        lines: Vec<(usize, Line)>,
        most: usize,
        texts: &[Text],
    ) -> Option<Row> {
        let blocks = (lines.first()?.0, lines.last()?.0);
        let from = (
            texts.get(blocks.0).map_or(0, |text| text.from.0),
            texts.get(blocks.1).map_or(0, |text| text.from.1),
        );
        let (mut bounds, mut rise) = (lines.first()?.1.bounds, lines.first()?.1.rise);
        let (mut apart, mut label) = (false, None);
        let mut main: Option<Line> = None;
        let mut beside: Vec<(f64, Vec<Atom>)> = Vec::new();
        for (at, (_, mut line)) in lines.into_iter().enumerate() {
            bounds = union(bounds, line.bounds);
            rise = (rise.0.min(line.rise.0), rise.1.max(line.rise.1));
            apart |= line.apart;
            label = label.or(line.label.take());
            if at == most {
                main = Some(line);
            } else {
                beside.push((middle(line.bounds).0, self.along(line).atoms));
            }
        }
        let mut main = main?;
        let letters = self.drawn.set(&main.atoms);
        main.beside.append(&mut beside);
        let main = self.along(main);
        Some(Row {
            page,
            atoms: main.atoms,
            mark: 0,
            label,
            bounds,
            along: main.along,
            rise,
            size: main.size,
            letters,
            rtl: main.rtl,
            apart,
            blocks,
            from,
            flow: 0,
            edge: 0,
            after: None,
        })
    }

    /// `line` with what stands on it beside its own atoms among them, each
    /// before the first of them that is further along the line.
    fn along(&self, mut line: Line) -> Line {
        if line.beside.is_empty() {
            return line;
        }
        let along = if line.rtl { -1.0 } else { 1.0 };
        let mut beside = std::mem::take(&mut line.beside);
        crate::sort::by(&mut beside, |a, b| (a.0 * along).total_cmp(&(b.0 * along)));
        let mut beside = beside.into_iter().peekable();
        let mut out = Vec::with_capacity(line.atoms.len() + beside.len());
        for atom in std::mem::take(&mut line.atoms) {
            if let Some(bounds) = self.drawn.bounds(atom) {
                let here = middle(bounds).0 * along;
                while let Some((_, atoms)) = beside.next_if(|(x, _)| x * along < here) {
                    out.extend(atoms);
                }
            }
            out.push(atom);
        }
        out.extend(beside.flat_map(|(_, atoms)| atoms));
        line.atoms = out;
        line
    }

    /// How each of the rows is set, and where those of each flow in a cell may end, as
    /// far from the end of the cell as they start from its start, or nearer. A row that
    /// starts after what stands at the start of its column is said to start as far in
    /// as it does from there.
    fn settings(&mut self) -> (Vec<Setting>, BTreeMap<usize, f64>) {
        // How many rows of each flow are read from the right, less the others.
        let mut ways: BTreeMap<usize, i64> = BTreeMap::new();
        for row in &self.rows {
            *ways.entry(row.flow).or_default() += if row.rtl { 1 } else { -1 };
        }
        let drawn = self.drawn;
        let mut out: Vec<Setting> = Vec::with_capacity(self.rows.len());
        // Where the rows of each flow start, and those after each thing in one.
        let mut starts: BTreeMap<usize, f64> = BTreeMap::new();
        let mut held: BTreeMap<usize, f64> = BTreeMap::new();
        for row in &mut self.rows {
            let rtl = ways.get(&row.flow).is_some_and(|way| *way > 0);
            let (setting, mark) = row.setting(drawn, rtl);
            row.mark = mark;
            row.after = row.after.filter(|_| row.rtl == rtl);
            let of = row.after.map_or(row.flow, |(after, _)| after);
            let start = starts.entry(of).or_insert(f64::INFINITY);
            *start = start.min(setting.from);
            let cell = self.cells.get(&row.flow);
            if let Some((x0, _, x1, _)) = cell.filter(|_| row.along == (1.0, 0.0)) {
                let (from, to) = if rtl { (-x1, -x0) } else { (*x0, *x1) };
                let aside = (setting.from - from).clamp(0.0, setting.size);
                let end = held.entry(row.flow).or_insert(f64::NEG_INFINITY);
                *end = end.max(to - aside);
            }
            out.push(setting);
        }
        for (row, setting) in self.rows.iter().zip(&mut out) {
            let Some((after, end)) = row.after else {
                continue;
            };
            let start = |number: usize| starts.get(&number).copied();
            let (Some(flow), Some(from)) = (start(row.flow), start(after)) else {
                continue;
            };
            let from = from.min(end + SET_OFF * setting.size);
            if end > flow && from > flow {
                setting.set_out(from - flow);
            }
        }
        (out, held)
    }
}

impl Row {
    fn of(self, flow: usize) -> Row {
        Row {
            flow,
            edge: flow,
            ..self
        }
    }

    /// How it is set, in a flow read from the right (`rtl`) or from the left, and how
    /// many of its atoms are the mark it opens with.
    fn setting(&self, drawn: &Drawn, rtl: bool) -> (Setting, usize) {
        let turn = |(from, to): (f64, f64)| if rtl { (-to, -from) } else { (from, to) };
        let words = drawn.words(&self.atoms, self.along);
        let places = words.iter().map(|word| turn((word.from, word.to)));
        let places: Vec<(f64, f64)> = places.collect();
        let start = |at: usize| places.get(at).map_or(0.0, |place| place.0);
        let mark = |label: &str, kind: MarkKind, from: f64, text: f64, aside: bool| Mark {
            label: label.to_string(),
            kind,
            from,
            text,
            aside,
            paired: false,
        };
        let (mark, atoms) = match (&self.label, words.as_slice()) {
            (Some((label, bounds)), [_, ..]) => {
                let kind = MarkKind::of(label).unwrap_or(MarkKind::Bullet);
                let from = turn((bounds.0, bounds.2)).0;
                (Some(mark(label, kind, from, start(0), true)), 0)
            }
            (None, [first, second, ..]) => {
                let by_face = is_bullet_by_face(&first.text, first.face, second.face);
                let by_face = by_face.then_some(MarkKind::Bullet);
                let kind = by_face.or_else(|| MarkKind::of(&first.text));
                let mark = kind.map(|kind| mark(&first.text, kind, start(0), start(1), false));
                (mark, if kind.is_some() { first.atoms } else { 0 })
            }
            _ => (None, 0),
        };
        let first = words.first().map_or("", |word| word.text.as_str());
        let last = words.last().map_or("", |word| word.text.as_str());
        let word = places.first().map_or(0.0, |place| place.1 - place.0);
        let unspaced = {
            let mut letters = first.char_indices();
            let second = letters.nth(1).map_or(first.len(), |(at, _)| at);
            let (one, rest) = first.split_at(second);
            no_space_between(one, rest)
        };
        let texts = words.iter().map(|word| word.text.as_str());
        let says = texts
            .clone()
            .find(|text| text.chars().any(char::is_alphanumeric));
        let setting = Setting {
            flow: self.flow,
            edge: self.edge,
            along: self.along,
            from: places
                .iter()
                .map(|place| place.0)
                .fold(f64::INFINITY, f64::min),
            to: places
                .iter()
                .map(|place| place.1)
                .fold(f64::NEG_INFINITY, f64::max),
            rise: self.rise,
            size: self.size,
            word: if unspaced {
                word.min(UNSPACED_WORD * self.size)
            } else {
                word
            },
            opens: says.map_or(Opens::Even, Opens::of),
            ends: ends_a_sentence(last),
            last: last.chars().next_back(),
            parts: is_in_parts(texts.zip(places.iter().copied()), self.size),
            apart: self.apart,
            letters: self.letters.clone(),
            mark,
        };
        (setting, atoms)
    }
}

/// A part of a text as it is written: its rows by their places.
#[derive(Clone, Debug)]
enum Leaf {
    /// A paragraph of the text.
    Text(Vec<usize>),
    /// A note, or a block no order was found for.
    Aside(Vec<usize>),
    /// An image, in [`Drawn::images`].
    Image(usize),
    Table(Frame),
}

/// The leaves of a text, each with the size of the heading it is.
type Leaves = Vec<Option<(Leaf, Option<u32>)>>;

/// The pages as they are written.
struct Writer<'a> {
    drawn: &'a Drawn,
    alts: &'a BTreeMap<usize, String>,
    rows: Vec<Row>,
    settings: Vec<Setting>,
    measure: Measure,
    /// The level of the headings of each size.
    levels: BTreeMap<u32, u8>,
    tables: BTreeMap<Frame, Table<Part>>,
    /// The formulas written, in [`Drawn::formulas`].
    formulas: BTreeSet<usize>,
}

/// What the pages of `sheets` hold, each block on the page it starts on, and the
/// formulas written among it.
pub(super) fn write(sheets: &mut Sheets) -> (BTreeMap<u32, Vec<ExportBlock>>, BTreeSet<usize>) {
    let mut rows = Rows {
        drawn: &sheets.drawn,
        lines: &mut sheets.lines,
        rows: Vec::new(),
        flows: 0,
        cells: BTreeMap::new(),
    };
    let mut out: BTreeMap<u32, Vec<ExportBlock>> = BTreeMap::new();
    let mut runs: Vec<Vec<Part>> = Vec::new();
    for pages in std::mem::take(&mut sheets.runs) {
        let mut parts = Vec::new();
        for (page, units) in pages {
            out.entry(page).or_default();
            parts.append(&mut rows.parts(page, units, None));
        }
        runs.push(parts);
    }
    let mut letters = Letters::default();
    for part in runs.iter().flatten() {
        if let Part::Rows(run) = part {
            let own = rows.rows.get(run.rows.clone()).filter(|_| !run.note);
            own.unwrap_or_default()
                .iter()
                .for_each(|row| letters.add(&row.letters));
        }
    }
    let mut tables = BTreeMap::new();
    for (frame, table) in std::mem::take(&mut sheets.tables) {
        let cells = table.cells.into_iter();
        let cells = cells.map(|(cell, page, units)| {
            let bounds = cell.quad.bounds();
            (cell, page, rows.parts(page, units, Some(bounds)))
        });
        let table = Table {
            rows: table.rows,
            columns: table.columns,
            headed: table.headed,
            cells: cells.collect(),
        };
        tables.insert(frame, table);
    }

    let (mut settings, held) = rows.settings();
    let cells = tables.values().flat_map(|table| &table.cells);
    let parts = runs
        .iter()
        .flatten()
        .chain(cells.flat_map(|(_, _, parts)| parts));
    let mut read: Vec<Range<usize>> = Vec::new();
    for part in parts {
        if let Part::Rows(run) = part {
            read.push(run.rows.clone());
            read.extend(run.among.iter().filter_map(|(_, what)| match what {
                Among::Rows(rows) => Some(rows.clone()),
                Among::Image(_) => None,
            }));
        }
    }
    let measure = Measure::of(&mut settings, &read, Body::of(&letters), &held);
    let mut writer = Writer {
        drawn: rows.drawn,
        alts: &sheets.alts,
        rows: rows.rows,
        settings,
        measure,
        levels: BTreeMap::new(),
        tables,
        formulas: BTreeSet::new(),
    };
    let runs: Vec<Leaves> = runs
        .into_iter()
        .map(|parts| writer.leaves(parts, true))
        .collect();
    let sizes = runs
        .iter()
        .flatten()
        .flatten()
        .filter_map(|(_, size)| *size);
    writer.levels = classify::levels(&crate::sort::set(sizes));
    for leaves in runs {
        for (page, block) in writer.blocks(leaves) {
            out.entry(page).or_default().push(block);
        }
    }
    (out, writer.formulas)
}

impl Writer<'_> {
    fn set(&self, rows: &[usize]) -> Vec<&Setting> {
        rows.iter()
            .filter_map(|row| self.settings.get(*row))
            .collect()
    }

    /// `parts`, which are read one after another, as the paragraphs they hold and
    /// what stands among those, with the headings found among them where they are the
    /// text of pages (`body`).
    fn leaves(&self, parts: Vec<Part>, body: bool) -> Leaves {
        let mut out: Vec<Leaf> = Vec::new();
        // The last paragraph of the text, and whether an image or a table stands
        // after the last row of it.
        let mut last: Option<(usize, bool)> = None;
        let put = |out: &mut Vec<Leaf>, last: &mut Option<(usize, bool)>, leaf: Leaf| {
            if let (Some((_, parted)), Leaf::Image(_) | Leaf::Table(_)) = (last, &leaf) {
                *parted = true;
            }
            out.push(leaf);
        };
        for part in parts {
            let run = match part {
                Part::Rows(run) => run,
                Part::Table(frame) => {
                    put(&mut out, &mut last, Leaf::Table(frame));
                    continue;
                }
            };
            let mut among = run.among.into_iter().peekable();
            let own: Vec<usize> = run.rows.clone().collect();
            let starts = self.measure.starts(&self.set(&own));
            let mut open: Option<usize> = None;
            for (at, start) in run.rows.zip(starts) {
                let here = match open.filter(|_| start == Start::Goes) {
                    Some(open) => open,
                    None => {
                        while let Some((_, what)) = among.next_if(|(before, _)| *before <= at) {
                            for leaf in self.among(what) {
                                put(&mut out, &mut last, leaf);
                            }
                        }
                        let over = last.filter(|_| !run.note && open.is_none());
                        let over = over.filter(|(leaf, parted)| match out.get(*leaf) {
                            Some(Leaf::Text(rows)) => self.goes_over(rows, at, *parted),
                            _ => false,
                        });
                        let new = match over {
                            Some(_) => None,
                            None if run.note => Some(Leaf::Aside(Vec::new())),
                            None => Some(Leaf::Text(Vec::new())),
                        };
                        out.extend(new);
                        over.map_or(out.len().saturating_sub(1), |(leaf, _)| leaf)
                    }
                };
                open = Some(here);
                match out.get_mut(here) {
                    Some(Leaf::Text(rows)) => {
                        rows.push(at);
                        last = Some((here, false));
                    }
                    Some(Leaf::Aside(rows)) => rows.push(at),
                    _ => {}
                }
            }
            for (_, what) in among {
                for leaf in self.among(what) {
                    put(&mut out, &mut last, leaf);
                }
            }
        }
        let texts = out.iter().map(|leaf| match leaf {
            Leaf::Text(rows) if body => self.set(rows),
            _ => Vec::new(),
        });
        let headings = self.measure.headings(&texts.collect::<Vec<_>>());
        out.into_iter().zip(headings).map(Some).collect()
    }

    /// Whether the row `at`, the first of its run, goes on with the paragraph `rows`
    /// before it, over the end of a column or over what stands between (`parted`).
    fn goes_over(&self, rows: &[usize], at: usize, parted: bool) -> bool {
        let first = rows.first().and_then(|row| self.settings.get(*row));
        let last = self.set(
            rows.get(rows.len().saturating_sub(LAST)..)
                .unwrap_or_default(),
        );
        let (Some(row), Some(first), Some(above)) = (self.settings.get(at), first, last.last())
        else {
            return false;
        };
        let between = parted || row.flow != above.flow;
        between && self.measure.goes_over(first, &last, row, !parted)
    }

    /// `what` stands among the rows of a text, as leaves of it.
    fn among(&self, what: Among) -> Vec<Leaf> {
        let rows = match what {
            Among::Image(at) => return vec![Leaf::Image(at)],
            Among::Rows(rows) => rows,
        };
        let own: Vec<usize> = rows.clone().collect();
        let mut out: Vec<Vec<usize>> = Vec::new();
        for (at, start) in rows.zip(self.measure.starts(&self.set(&own))) {
            match out.last_mut().filter(|_| start == Start::Goes) {
                Some(rows) => rows.push(at),
                None => out.push(vec![at]),
            }
        }
        out.into_iter().map(Leaf::Aside).collect()
    }

    /// `leaves` as blocks, each with the page it starts on.
    fn blocks(&mut self, mut leaves: Leaves) -> Vec<(u32, ExportBlock)> {
        let read = leaves.iter().flatten().map(|(leaf, heading)| {
            let rows = match leaf {
                Leaf::Text(rows) => self.set(rows),
                _ => return lists::Leaf::Object,
            };
            match rows.split_first() {
                Some((first, under)) if heading.is_none() => {
                    let text = first.mark.as_ref().map_or(f64::INFINITY, |mark| mark.text);
                    let from = under.iter().map(|row| row.from);
                    let hung = from.clone().all(|from| from >= text - 0.5 * first.size);
                    lists::Leaf::Text {
                        first,
                        from: from.fold(first.from, f64::min),
                        hangs: hung && !under.is_empty(),
                    }
                }
                _ => lists::Leaf::Heading,
            }
        });
        let nodes = lists::read(&read.collect::<Vec<_>>(), &self.measure);
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            let first = match &node {
                Node::Leaf(at) => Some(*at),
                Node::List(items) => items.first().map(|(first, _)| *first),
            };
            let leaf = first.and_then(|at| leaves.get(at)).and_then(Option::as_ref);
            let page = leaf.and_then(|(leaf, _)| self.page_of(leaf)).unwrap_or(0);
            out.extend(self.node(node, &mut leaves).map(|block| (page, block)));
        }
        out
    }

    fn page_of(&self, leaf: &Leaf) -> Option<u32> {
        match leaf {
            Leaf::Text(rows) | Leaf::Aside(rows) => Some(self.rows.get(*rows.first()?)?.page),
            Leaf::Image(at) => Some(self.drawn.images.get(*at)?.at.page),
            Leaf::Table((page, _)) => Some(*page),
        }
    }

    fn node(&mut self, node: Node, leaves: &mut Leaves) -> Option<ExportBlock> {
        let items = match node {
            Node::Leaf(at) => {
                let (leaf, heading) = leaves.get_mut(at)?.take()?;
                return self.leaf(leaf, heading);
            }
            Node::List(items) => items,
        };
        let mut out: Vec<ExportItem> = Vec::with_capacity(items.len());
        let mut ordered = false;
        for (first, held) in items {
            let Some((Leaf::Text(rows), _)) = leaves.get_mut(first).and_then(Option::take) else {
                continue;
            };
            let setting = rows.first().and_then(|row| self.settings.get(*row));
            let mark = setting.and_then(|setting| setting.mark.clone());
            let skip = rows.first().and_then(|row| self.rows.get(*row));
            let skip = skip.map_or(0, |row| row.mark);
            let mut blocks: Vec<ExportBlock> = Vec::new();
            blocks.extend(self.text(&rows, skip).map(Composed::block));
            for node in held {
                blocks.extend(self.node(node, leaves));
            }
            if out.is_empty() {
                ordered = mark.as_ref().is_some_and(|mark| mark.kind.is_number());
            }
            out.push(ExportItem {
                label: mark.map(|mark| mark.label),
                value: None,
                blocks,
            });
        }
        let start = if ordered { self.number(&mut out) } else { 1 };
        (!out.is_empty()).then_some(ExportBlock::List {
            ordered,
            start,
            items: out,
            inferred: true,
        })
    }

    /// Gives `items` the numbers their labels are, and gives the first's.
    fn number(&self, items: &mut [ExportItem]) -> i32 {
        let labels = items.iter().map(|item| item.label.as_deref());
        let labels: Vec<Option<&str>> = labels.collect();
        let mut next = 1;
        let mut numbers = Vec::with_capacity(items.len());
        for number in classify::numbered(&labels, None) {
            let own = number.unwrap_or(next);
            next = own.saturating_add(1);
            numbers.push(own);
        }
        number_items(items, &numbers)
    }

    fn leaf(&mut self, leaf: Leaf, heading: Option<u32>) -> Option<ExportBlock> {
        let rows = match leaf {
            Leaf::Image(at) => {
                let mut text = Composer::default();
                self.image(at, &mut text);
                return text.finish(self.drawn, true).map(Composed::block);
            }
            // A part of a table that began on a page before is that page's.
            Leaf::Table(frame) => {
                let table = self.tables.remove(&frame)?;
                return self.table(table);
            }
            Leaf::Text(rows) | Leaf::Aside(rows) => rows,
        };
        let text = self.text(&rows, 0)?;
        let level = heading.and_then(|size| self.levels.get(&size).copied());
        Some(match level {
            Some(level) => ExportBlock::Heading {
                level,
                content: marks::not_strong(text.content),
                provenance: text.provenance,
            },
            None => text.block(),
        })
    }

    /// `table` as a block; none where no cell of it holds anything.
    fn table(&mut self, table: Table<Part>) -> Option<ExportBlock> {
        let mut cells = Vec::with_capacity(table.cells.len());
        for (cell, _, parts) in table.cells {
            let leaves = self.leaves(parts, false);
            let blocks = self.blocks(leaves).into_iter();
            let mut blocks: Vec<ExportBlock> = blocks.map(|(_, block)| block).collect();
            let header = cell.row < table.headed;
            if header {
                marks::head(&mut blocks);
            }
            cells.push(ExportCell {
                row: cell.row,
                column: cell.column,
                row_span: cell.row_span,
                col_span: cell.col_span,
                header,
                blocks,
            });
        }
        let holds = cells.iter().any(|cell| !cell.blocks.is_empty());
        holds.then_some(ExportBlock::Table {
            cells,
            rows: table.rows,
            columns: table.columns,
            inferred: true,
        })
    }

    /// Adds the image `at` to `text`, with its link.
    fn image(&self, at: usize, text: &mut Composer) {
        let drawn = self.drawn.images.get(at);
        let image = ExportImage {
            alt: self.alts.get(&at).cloned(),
            placements: drawn.map(|image| image.at).into_iter().collect(),
        };
        text.image(image, &[at], drawn.and_then(|image| image.link));
    }

    /// The text of `rows`, without the first `skip` atoms of it, which are the mark
    /// of an item.
    fn text(&mut self, rows: &[usize], skip: usize) -> Option<Composed> {
        let mut text = Composer::default();
        let mut atoms = Vec::new();
        for row in rows {
            atoms.extend(
                self.rows
                    .get_mut(*row)
                    .map(|row| std::mem::take(&mut row.atoms)),
            );
        }
        for atom in atoms.into_iter().flatten().skip(skip) {
            match atom {
                Atom::Piece(at) => text.piece(self.drawn, at, self.drawn.drawn_as(at)),
                Atom::Image(at) => self.image(at, &mut text),
            }
        }
        let text = text.finish(self.drawn, true)?;
        self.formulas.extend(&text.formulas);
        Some(text)
    }
}
