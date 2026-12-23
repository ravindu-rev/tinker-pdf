//! Pages read with no structure tree to say what their text is.
//!
//! Each page is interpreted once for the order of its text ([`Batch`]) and for
//! its ruled tables, which are joined across the pages ([`Joiner`]). What a walk
//! of its regions meets is what it holds, in reading order ([`Unit`]): blocks of
//! lines, images and tables, running heads, running feet, page numbers and what
//! an artifact scope draws aside. A cell of a table holds the same.
//!
//! # Rows
//!
//! The page's lines are not yet its rows. A character off the baseline starts a
//! line of its own, so an exponent cuts the line it stands on in three, and a
//! fraction is a line over its bar and one under it. The lines that share a
//! row are read along it as one ([`Row`]); a formula that draws whole lines
//! stands where it is on the row beside it, as an image does
//! ([`Sheets::gather`], [`standing`]), and by itself where it is on none.
//!
//! # Paragraphs
//!
//! Rows go on in one paragraph where the order has them in one block, or has cut
//! a block of the page's text between them for the size of a line that is none of
//! a row's own or for a turned line drawn in between: they are asked again, row
//! against row, what cuts a block of the order, a gap and a change of size
//! ([`goes_on`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::{TextChar, TextLine, WritingMode};

use super::text::{Atom, Composer, Drawn, Reader};
use super::{pictures, Export, ExportBlock, ExportCell, ExportImage, ExportWarning};
use crate::math::Formulas;
use crate::observe::Fill;
use crate::reading_order::{
    runs_across, Batch, InferenceOptions, Met, ReadPage, Role, BLOCK_GAP_LINES, BLOCK_SIZE_RATIO,
};
use crate::structure::Place;
use crate::tables::{
    headed, shaded_rows, Centres, HeaderEvidence, InferredCell, InferredTable, Joiner, TableGrid,
    TablePage, TableWarning,
};
use crate::{Document, Page};

/// `(x0, y0, x1, y1)`.
type Bounds = (f64, f64, f64, f64);

/// The rectangle a ruled table is bound by, on its page: no other table's.
type Frame = (u32, [u64; 4]);

fn frame(page: u32, (x0, y0, x1, y1): Bounds) -> Frame {
    (page, [x0, y0, x1, y1].map(f64::to_bits))
}

/// What pages with no structure tree hold ([`read`]).
pub(super) struct Pages {
    /// The blocks of each page read, in reading order.
    pub(super) pages: BTreeMap<u32, Vec<ExportBlock>>,
    pub(super) warnings: Vec<ExportWarning>,
}

impl Pages {
    pub(super) fn whole(self) -> Export {
        Export {
            blocks: self.pages.into_values().flatten().collect(),
            warnings: self.warnings,
        }
    }
}

/// Reads `runs`, each a run of the pages of `document`, in order, as those of a
/// document with no structure tree.
pub(super) fn read(document: &Document, runs: &[Range<u32>]) -> Pages {
    let mut sheets = Sheets {
        formulas: Formulas::of(None),
        drawn: Drawn::default(),
        lines: Vec::new(),
        pages: Vec::new(),
        cells: BTreeMap::new(),
        tables: BTreeMap::new(),
        alts: BTreeMap::new(),
        warnings: Vec::new(),
    };
    // What an artifact scope draws is read as one: it says what the page's
    // furniture is.
    let options = InferenceOptions {
        hide_structure: true,
    };
    for run in runs {
        let mut batch = Batch::beside_tables(document, options, run.end);
        let mut joiner = Joiner::new(run.end);
        for number in run.clone() {
            match batch.page(number) {
                Some(page) => {
                    let read = batch.read(&page);
                    sheets.read(&page, read, &mut joiner);
                }
                None => joiner.skip(),
            }
            while let Some(ended) = joiner.ended() {
                sheets.ended(ended);
            }
        }
        while let Some(ended) = joiner.last() {
            sheets.ended(ended);
        }
    }
    sheets.write()
}

/// A part of what a page or a cell of a table holds, in the order it is read.
#[derive(Debug)]
enum Unit {
    Text(Text),
    /// An image that stands in no line, in [`Drawn::images`].
    Image(usize),
    Table(Frame),
}

/// A block of lines.
#[derive(Clone, Debug)]
struct Text {
    /// Its lines, in [`Sheets::lines`].
    lines: Range<usize>,
    /// The images its lines stand round, in [`Drawn::images`].
    images: Vec<usize>,
    /// What it is read in, before and after others of the same: the body, or
    /// the notes under it, of a band of the page and a column.
    flow: (bool, usize, Option<usize>),
    /// The blocks of the page's text its first and its last line are of.
    from: (usize, usize),
    /// Whether it stands where the stream drew it among the others, for want of
    /// an order: a turned line, or a vertical one.
    among: bool,
}

/// A line of a page's text, or the part of one a column or a cell holds.
#[derive(Debug)]
struct Line {
    /// Its place in [`Drawn::at`], until its page is read.
    at: u32,
    /// What it draws, in the order it is read. Nothing for a line whose own is
    /// put in another.
    atoms: Vec<Atom>,
    /// What stands on it beside that, each by the middle of its width: an
    /// image, or a formula that draws lines of its own.
    beside: Vec<(f64, Vec<Atom>)>,
    bounds: Bounds,
    /// The size its largest character is set at.
    size: f64,
    /// How many characters it has, white space aside.
    letters: usize,
    /// Whether any of them is of no formula.
    prose: bool,
    /// Whether what it draws is none of the text, as a running head is not, and
    /// what stands on it with it.
    left_out: bool,
    /// Whether it runs along the page's `x` axis, and which way it runs.
    across: bool,
    along: (f64, f64),
    /// From its foot to its top, up from the way it runs.
    rise: (f64, f64),
    rtl: bool,
    /// Whether it is a formula set apart from the text.
    apart: bool,
}

impl Line {
    /// Reads `line`, or leaves all it draws out of the text.
    fn read(reader: &mut Reader<'_>, line: &TextLine, kept: bool) -> Line {
        let at = reader.block();
        let place = Place { at, stated: None };
        reader.line(at, line, &mut |c| (kept && !c.artifact).then_some(place));
        let along = direction(line);
        let mut size = 0.0f64;
        let mut bounds: Option<Bounds> = None;
        let mut rise = (f64::INFINITY, f64::NEG_INFINITY);
        let says = |c: &TextChar| c.text.chars().any(|c| !c.is_whitespace());
        for c in line.chars.iter().filter(|c| c.quad.is_finite()) {
            let own = c.quad.bounds();
            size = size.max(c.size);
            bounds = Some(bounds.map_or(own, |bounds| union(bounds, own)));
            for (x, y) in [c.quad.ul, c.quad.ur, c.quad.ll, c.quad.lr] {
                let up = y * along.0 - x * along.1;
                rise = (rise.0.min(up), rise.1.max(up));
            }
        }
        Line {
            at,
            atoms: Vec::new(),
            beside: Vec::new(),
            bounds: bounds.unwrap_or_default(),
            along,
            rise,
            size,
            letters: 0,
            prose: false,
            left_out: !kept && line.chars.iter().any(says),
            across: bounds.is_some() && runs_across(line),
            rtl: line.rtl,
            apart: false,
        }
    }
}

/// Which way `line` runs, as a vector one long: along the page's `x` axis where
/// it runs nearly so, or where nothing says.
fn direction(line: &TextLine) -> (f64, f64) {
    if line.wmode == WritingMode::Vertical {
        return (0.0, -1.0);
    }
    if runs_across(line) {
        return (1.0, 0.0);
    }
    let mut edges = line.chars.iter().filter_map(|c| {
        let (dx, dy) = (c.quad.lr.0 - c.quad.ll.0, c.quad.lr.1 - c.quad.ll.1);
        let length = (dx * dx + dy * dy).sqrt();
        (length.is_finite() && length > 0.0).then_some((dx / length, dy / length))
    });
    edges.next().unwrap_or((1.0, 0.0))
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

/// The rectangle round `lines`; one that holds nothing for none.
fn extent(lines: &[Line]) -> Bounds {
    let none = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    lines
        .iter()
        .fold(none, |bounds, line| union(bounds, line.bounds))
}

fn middle((x0, y0, x1, y1): Bounds) -> (f64, f64) {
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

/// What the cells of a ruled table hold, by their places in it, before the
/// table is known to be whole.
struct Cells {
    units: Vec<Vec<Unit>>,
    /// Which of its rows are shaded, and whether a heavier rule is under the
    /// first.
    shaded: Vec<bool>,
    ruled: bool,
}

/// A ruled table, all its parts.
struct Table {
    rows: usize,
    columns: usize,
    headed: usize,
    cells: Vec<(InferredCell, Vec<Unit>)>,
}

/// The pages as they are read.
struct Sheets {
    formulas: Formulas<'static>,
    drawn: Drawn,
    /// The lines of the pages, those no text of the export has among them.
    lines: Vec<Line>,
    /// What each page holds.
    pages: Vec<(u32, Vec<Unit>)>,
    /// The parts of tables on the pages read, those nested in their cells among
    /// them.
    cells: BTreeMap<Frame, Cells>,
    /// The tables that have ended, each by the frame of its first part.
    tables: BTreeMap<Frame, Table>,
    /// The alternate text stated for a drawing of an image (14.9.3), by its
    /// place in [`Drawn::images`].
    alts: BTreeMap<usize, String>,
    warnings: Vec<ExportWarning>,
}

/// An image or a formula that may stand in a line of text.
struct Object {
    bounds: Option<Bounds>,
    /// What draws it: an image, or the lines of a formula, by their places in
    /// [`Sheets::lines`].
    of: Drawing,
}

enum Drawing {
    Image(usize),
    Lines(Vec<usize>, bool),
}

impl Sheets {
    fn read(&mut self, page: &Page, read: ReadPage, joiner: &mut Joiner) {
        let number = page.index();
        let ReadPage {
            inferred,
            observed,
            tables,
        } = read;
        if let Some(reason) = inferred.order.declined() {
            let page = number;
            self.warnings
                .push(ExportWarning::OrderDeclined { page, reason });
        }
        self.warn(number, &tables.tables.warnings);

        let mut zones = Vec::new();
        for (zone, glyphs) in self.formulas.on(page, &observed.text) {
            if zone.tree.is_none() {
                self.warnings
                    .push(ExportWarning::FormulaUnread { page: number });
                continue;
            }
            zones.push((zone, glyphs));
        }
        let formulas = self.drawn.formulas.len();
        let first = self.lines.len();
        let mut leaf = Leaf {
            page: number,
            reader: self.drawn.page(number, zones),
            lines: &mut self.lines,
            cells: &mut self.cells,
            fills: &observed.fills,
            sources: Vec::new(),
        };
        let blocks = inferred.order.blocks.iter().zip(&inferred.places);
        let mut units: Vec<Option<Unit>> = Vec::with_capacity(inferred.order.blocks.len());
        for (block, place) in blocks {
            // A table's lines are read a cell at a time, below.
            if let Some(bounds) = place.frame {
                units.push(Some(Unit::Table(frame(number, bounds))));
                continue;
            }
            let kept = !matches!(
                block.role,
                Role::RunningHead | Role::RunningFoot | Role::PageNumber | Role::Artifact
            );
            let lines = leaf.lines(block.lines.iter(), kept);
            units.push(kept.then(|| {
                Unit::Text(Text {
                    lines,
                    images: Vec::new(),
                    flow: (block.role == Role::Footnote, block.section, block.column),
                    from: place.from,
                    among: place.among,
                })
            }));
        }
        let ruled = &tables.tables.tables;
        if !ruled.is_empty() {
            let blocks = observed.text.blocks().iter();
            let lines = blocks.flat_map(|block| &block.lines);
            leaf.sources = lines
                .flat_map(|line| line.chars.iter().map(move |_| line))
                .collect();
        }
        for table in ruled {
            leaf.table(table, &table.permutation);
        }
        leaf.reader.finish();

        let mut objects = self.gather(first, formulas);
        let mut pictures = pictures(number, &page.images_undecoded());
        pictures.retain(|picture| !picture.cell);
        for picture in pictures {
            let drawing = self.drawn.image(picture.at, picture.matrix);
            let props = picture.sequence;
            let props = props.and_then(|sequence| observed.text.mcid_props.get(&sequence));
            if let Some(alt) = props.and_then(|props| props.alt.clone()) {
                self.alts.insert(drawing, alt);
            }
            objects.push(Object {
                bounds: self.drawn.bounds(Atom::Image(drawing)),
                of: Drawing::Image(drawing),
            });
        }
        let left = self.stand(first, objects);
        let left = self.stand_in_cells(number, ruled, left);

        // A table all of whose characters an artifact scope draws is no block of
        // the order, and has a place in it as an image has: one may stand in its
        // cells, or the rest of it overleaf.
        let frames = inferred.places.iter().filter_map(|place| place.frame);
        let read = crate::sort::set(frames.map(|bounds| frame(number, bounds)));
        let bare = ruled.iter().map(|table| table.bounds.bounds());
        let bare = bare.map(|bounds| (frame(number, bounds), bounds));
        let mut others: Vec<(Unit, Bounds)> = left
            .into_iter()
            .map(|(drawing, bounds)| (Unit::Image(drawing), bounds))
            .collect();
        others.extend(bare.filter_map(|(frame, bounds)| {
            let bare = !read.contains(&frame);
            bare.then_some((Unit::Table(frame), bounds))
        }));
        let bounds: Vec<Bounds> = others.iter().map(|(_, bounds)| *bounds).collect();
        let mut others: Vec<Option<Unit>> =
            others.into_iter().map(|(unit, _)| Some(unit)).collect();
        let mut out: Vec<Unit> = Vec::with_capacity(units.len() + others.len());
        for met in inferred.walk(&bounds) {
            match met {
                Met::Block(at) => out.extend(units.get_mut(at).and_then(Option::take)),
                Met::Image(at) => {
                    let unit = others.get_mut(at).and_then(Option::take);
                    let own = bounds.get(at).copied().unwrap_or_default();
                    match unit {
                        Some(Unit::Image(at)) => self.put_image(&mut out, at, own),
                        unit => out.extend(unit),
                    }
                }
            }
        }
        self.pages.push((number, out));
        joiner.inferred(page, observed, tables);
    }

    /// Puts the image `at`, whose box is `own`, after `units`, or in the last of
    /// them where that is a block of lines it stands among: one that is above
    /// its top and below its foot.
    fn put_image(&self, units: &mut Vec<Unit>, at: usize, own: Bounds) {
        let last = units
            .iter_mut()
            .rev()
            .find(|unit| !matches!(unit, Unit::Image(_)));
        if let Some(Unit::Text(text)) = last {
            let lines = self.lines.get(text.lines.clone()).unwrap_or_default();
            let (_, y0, _, y1) = extent(lines);
            if !text.among && y0 <= own.1 && own.3 <= y1 {
                text.images.push(at);
                return;
            }
        }
        units.push(Unit::Image(at));
    }

    /// Names what reading the tables of `page` had to tolerate. That one may go
    /// on overleaf is no more to say of it: it is joined to what it goes on in.
    fn warn(&mut self, page: u32, warnings: &[TableWarning]) {
        let warnings = warnings.iter().cloned();
        let said = warnings.filter(|warning| *warning != TableWarning::MayContinue);
        self.warnings
            .extend(said.map(|warning| ExportWarning::Table { page, warning }));
    }

    /// Gives each line read from `first` on what it draws, and puts the lines
    /// that formulas alone draw, those numbered from `formulas` on, where they
    /// belong: with the line of text a part of the formula is in, or else
    /// together, as an object that may stand in one.
    fn gather(&mut self, first: usize, formulas: usize) -> Vec<Object> {
        let count = self.drawn.formulas.len() - formulas;
        // The formulas that draw a line together are put in one place: each is
        // under the first of them.
        let mut under: Vec<usize> = (0..count).collect();
        // The line of text each formula is written in.
        let mut home: Vec<Option<usize>> = vec![None; count];
        let mut alone: Vec<(usize, usize)> = Vec::new();
        for (at, line) in self.lines.iter_mut().enumerate().skip(first) {
            line.atoms = self.drawn.at.remove(&line.at).unwrap_or_default();
            let mut parts: Vec<(usize, bool)> = Vec::new();
            for atom in &line.atoms {
                let Atom::Piece(piece) = atom else { continue };
                line.letters += self.drawn.letters(*piece);
                match self.drawn.pieces.get(*piece).and_then(|piece| piece.zone) {
                    Some((number, here)) => parts.push((number - formulas, here)),
                    None => line.prose = true,
                }
            }
            if line.prose {
                for (number, _) in parts.iter().filter(|(_, here)| *here) {
                    if let Some(home) = home.get_mut(*number) {
                        *home = Some(at);
                    }
                }
            } else if let Some((number, _)) = parts.first().copied() {
                for (other, _) in parts {
                    let (a, b) = (root(&mut under, number), root(&mut under, other));
                    if let Some(slot) = under.get_mut(a.max(b)) {
                        *slot = a.min(b);
                    }
                }
                alone.push((at, number));
            }
        }
        let mut homes: BTreeMap<usize, usize> = BTreeMap::new();
        for (number, home) in home.iter().enumerate() {
            if let Some(home) = home {
                homes.entry(root(&mut under, number)).or_insert(*home);
            }
        }
        let mut together: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, number) in alone {
            let set = root(&mut under, number);
            let Some(home) = homes.get(&set) else {
                together.entry(set).or_default().push(at);
                continue;
            };
            let atoms = self.lines.get_mut(at).map(|line| {
                let atoms = std::mem::take(&mut line.atoms);
                (middle(line.bounds).0, atoms)
            });
            if let Some(line) = self.lines.get_mut(*home) {
                line.beside.extend(atoms);
            }
        }
        let mut objects: BTreeMap<usize, Object> = BTreeMap::new();
        for (set, lines) in together {
            let of = Drawing::Lines(lines, false);
            objects.insert(set, Object { bounds: None, of });
        }
        for number in 0..count {
            let set = root(&mut under, number);
            let formula = self.drawn.formulas.get(formulas + number);
            let zone = formula.map(|drawn| &drawn.formula.zone);
            let Some((zone, object)) = zone.zip(objects.get_mut(&set)) else {
                continue;
            };
            if zone.quad.is_finite() {
                let own = zone.quad.bounds();
                object.bounds = Some(object.bounds.map_or(own, |bounds| union(bounds, own)));
            }
            if let Drawing::Lines(_, apart) = &mut object.of {
                *apart |= zone.display;
            }
        }
        objects.into_values().collect()
    }

    /// Puts each of `objects` in the line it stands in, of those read from
    /// `first` on, and gives the images that stand in none, with their boxes. A
    /// formula that stands in none is a line by itself; an image that stands in
    /// a line that is left out goes with it, and so does one drawn at no finite
    /// place.
    fn stand(&mut self, first: usize, objects: Vec<Object>) -> Vec<(usize, Bounds)> {
        let lines = self.lines.iter().enumerate().skip(first);
        let lines: Vec<(usize, Bounds, f64)> = lines
            .filter(|(_, line)| (line.prose || line.left_out) && line.across)
            .map(|(at, line)| (at, line.bounds, line.size))
            .collect();
        let asked: Vec<(Option<Bounds>, f64)> = objects
            .iter()
            .map(|object| match object.of {
                Drawing::Image(_) => (object.bounds, BLOCK_GAP_LINES),
                Drawing::Lines(..) => (object.bounds, f64::INFINITY),
            })
            .collect();
        let mut left = Vec::new();
        for (object, found) in objects.into_iter().zip(standing(&asked, &lines)) {
            let line = found.and_then(|at| self.lines.get_mut(at));
            match (object.of, object.bounds, line) {
                (Drawing::Image(at), Some(bounds), Some(line)) => {
                    if !line.left_out {
                        line.beside.push((middle(bounds).0, vec![Atom::Image(at)]));
                    }
                }
                (Drawing::Image(at), Some(bounds), None) => left.push((at, bounds)),
                (Drawing::Image(_), None, _) => {}
                (Drawing::Lines(lines, apart), bounds, line) => {
                    let on = line.filter(|line| !line.left_out).and(found);
                    self.stand_formula(&lines, apart, bounds, on);
                }
            }
        }
        left
    }

    /// Puts a formula that `lines` alone draw, set `apart` from the text or not,
    /// in the line `on`, or in the first of its own where it stands in none.
    fn stand_formula(
        &mut self,
        lines: &[usize],
        apart: bool,
        bounds: Option<Bounds>,
        on: Option<usize>,
    ) {
        let mut atoms = Vec::new();
        for at in lines {
            if let Some(line) = self.lines.get_mut(*at) {
                atoms.append(&mut line.atoms);
            }
        }
        if let Some((line, bounds)) = on.and_then(|on| self.lines.get_mut(on)).zip(bounds) {
            line.beside.push((middle(bounds).0, atoms));
        } else if let Some(line) = lines.first().and_then(|at| self.lines.get_mut(*at)) {
            line.atoms = atoms;
            line.apart = apart;
            if let Some(bounds) = bounds.filter(|_| line.across) {
                (line.bounds, line.rise) = (bounds, (bounds.1, bounds.3));
            }
        }
    }

    /// Puts each of the images `left` that most of lies in a cell of one of the
    /// tables `ruled` in it, and gives the others.
    fn stand_in_cells(
        &mut self,
        page: u32,
        ruled: &[InferredTable],
        left: Vec<(usize, Bounds)>,
    ) -> Vec<(usize, Bounds)> {
        let mut left: Vec<Option<(usize, Bounds)>> = left.into_iter().map(Some).collect();
        if !(ruled.is_empty() || left.is_empty()) {
            let centres = left
                .iter()
                .map(|image| image.map(|(_, bounds)| middle(bounds)));
            let centres = Centres::at(centres.collect());
            for table in ruled {
                self.stand_in(page, table, &centres, &mut left);
            }
        }
        left.into_iter().flatten().collect()
    }

    fn stand_in(
        &mut self,
        page: u32,
        table: &InferredTable,
        centres: &Centres,
        left: &mut [Option<(usize, Bounds)>],
    ) {
        let bounds = table.bounds.bounds();
        if centres.held(bounds).is_empty() {
            return;
        }
        for (cell, place) in table.cells.iter().zip(0usize..) {
            for nested in &cell.tables {
                self.stand_in(page, &nested.table, centres, left);
            }
            let quad = cell.quad.bounds();
            let mut held: Vec<(usize, Bounds)> = Vec::new();
            for at in centres.held(quad) {
                let slot = left.get_mut(at);
                held.extend(slot.and_then(|slot| slot.take_if(|(_, own)| mostly_in(*own, quad))));
            }
            if held.is_empty() {
                continue;
            }
            crate::sort::by(&mut held, |a, b| {
                b.1 .3.total_cmp(&a.1 .3).then(a.0.cmp(&b.0))
            });
            let units = self.cells.get_mut(&frame(page, bounds));
            let Some(units) = units.and_then(|cells| cells.units.get_mut(place)) else {
                continue;
            };
            let mut own = std::mem::take(units);
            let mut held = held.into_iter().peekable();
            let mut out = Vec::with_capacity(own.len() + held.len());
            for unit in own.drain(..) {
                let top = match &unit {
                    Unit::Text(text) => {
                        extent(self.lines.get(text.lines.clone()).unwrap_or_default()).3
                    }
                    Unit::Table((_, bits)) => f64::from_bits(bits[3]),
                    Unit::Image(_) => f64::NEG_INFINITY,
                };
                while let Some((at, bounds)) = held.next_if(|(_, bounds)| bounds.3 > top) {
                    self.put_image(&mut out, at, bounds);
                }
                out.push(unit);
            }
            for (at, bounds) in held {
                self.put_image(&mut out, at, bounds);
            }
            let units = self.cells.get_mut(&frame(page, bounds));
            if let Some(units) = units.and_then(|cells| cells.units.get_mut(place)) {
                *units = out;
            }
        }
    }

    /// Puts the tables that begin on a page together, once every one of them
    /// has ended.
    fn ended(&mut self, ended: TablePage) {
        for table in ended.tables {
            let TableGrid::Inferred(grid) = table.grid else {
                continue;
            };
            let mut left = grid.cells.into_iter();
            let mut out = Table {
                rows: grid.rows,
                columns: grid.columns,
                headed: 0,
                cells: Vec::new(),
            };
            let mut whole: Option<Frame> = None;
            let (mut shaded, mut ruled) = (Vec::new(), false);
            for part in table.parts {
                let own = part.bounds.map(|quad| frame(part.page, quad.bounds()));
                let Some((own, cells)) = own.and_then(|own| Some((own, self.cells.remove(&own)?)))
                else {
                    continue;
                };
                if whole.is_none() {
                    (whole, ruled) = (Some(own), cells.ruled);
                }
                // The rows of the header it repeats are none of the table's.
                let repeated = part.repeated.iter();
                let repeated = repeated.map(|cell| cell.row.saturating_add(cell.row_span));
                let repeated = repeated.max().unwrap_or(0);
                out.headed = out.headed.max(repeated);
                shaded.extend(cells.shaded.into_iter().skip(repeated));
                let units = cells.units.into_iter().skip(part.repeated.len());
                let mut held: Vec<(InferredCell, Vec<Unit>)> = Vec::new();
                for units in units {
                    held.extend(left.next().map(|cell| (cell, units)));
                }
                self.nested(part.page, &held);
                out.cells.append(&mut held);
            }
            out.headed = out.headed.max(headed(&shaded, ruled));
            self.warn(ended.index, &grid.warnings);
            if let Some(whole) = whole {
                self.tables.insert(whole, out);
            }
        }
    }

    /// Puts the tables nested in `cells`, a table's on `page`, together.
    fn nested(&mut self, page: u32, cells: &[(InferredCell, Vec<Unit>)]) {
        for table in cells.iter().flat_map(|(cell, _)| &cell.tables) {
            let table = &table.table;
            let own = frame(page, table.bounds.bounds());
            let Some(held) = self.cells.remove(&own) else {
                continue;
            };
            let cells: Vec<(InferredCell, Vec<Unit>)> =
                table.cells.iter().cloned().zip(held.units).collect();
            self.warn(page, &table.warnings);
            self.nested(page, &cells);
            let table = Table {
                rows: table.rows,
                columns: table.columns,
                headed: headed(&held.shaded, held.ruled),
                cells,
            };
            self.tables.insert(own, table);
        }
    }

    /// The pages as blocks.
    fn write(mut self) -> Pages {
        let mut writer = Writer {
            drawn: &self.drawn,
            lines: &mut self.lines,
            tables: self.tables,
            alts: &self.alts,
            formulas: BTreeSet::new(),
        };
        let mut pages = BTreeMap::new();
        for (page, units) in self.pages {
            pages.insert(page, writer.blocks(units));
        }
        self.warnings.extend(self.drawn.unwritten(&writer.formulas));
        Pages {
            pages,
            warnings: self.warnings,
        }
    }
}

/// The first of the formulas that are put where the one `at` is.
fn root(under: &mut [usize], mut at: usize) -> usize {
    while let Some(next) = under.get(at).copied().filter(|next| *next != at) {
        let past = under.get(next).copied().unwrap_or(next);
        if let Some(slot) = under.get_mut(at) {
            *slot = past;
        }
        at = past;
    }
    at
}

/// Whether half of `own` or more lies in `cell`.
fn mostly_in(own: Bounds, cell: Bounds) -> bool {
    let across = own.2.min(cell.2) - own.0.max(cell.0);
    let up = own.3.min(cell.3) - own.1.max(cell.1);
    let whole = (own.2 - own.0) * (own.3 - own.1);
    across >= 0.0 && up >= 0.0 && across * up >= whole / 2.0
}

/// For each of `objects`, which of `lines` it stands in, by the line's place in
/// [`Sheets::lines`]: one that has the middle of it between its foot and its
/// top, and that it reaches along the row to within an em, the nearest where two
/// have. An object is its rectangle and how many of the line's heights it may
/// be tall; a line its rectangle and its size.
///
/// The page is read from its top down, a line open from its top to its foot, so
/// an object is asked against the two open lines round it and no others.
fn standing(
    objects: &[(Option<Bounds>, f64)],
    lines: &[(usize, Bounds, f64)],
) -> Vec<Option<usize>> {
    let mut by_start: Vec<(f64, usize)> = (0..)
        .zip(lines)
        .map(|(at, (_, bounds, _))| (bounds.0, at))
        .collect();
    crate::sort::by(&mut by_start, |a, b| {
        a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
    });
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Turn {
        Opens,
        Asks,
        Shuts,
    }
    let mut turns: Vec<(f64, Turn, usize)> = Vec::new();
    for (rank, (_, at)) in by_start.iter().enumerate() {
        if let Some((_, (_, foot, _, top), _)) = lines.get(*at) {
            turns.push((*top, Turn::Opens, rank));
            turns.push((*foot, Turn::Shuts, rank));
        }
    }
    let asks = objects.iter().enumerate();
    turns.extend(asks.filter_map(|(at, (bounds, _))| Some((middle((*bounds)?).1, Turn::Asks, at))));
    crate::sort::by(&mut turns, |a, b| {
        b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2)))
    });
    let mut open: BTreeSet<usize> = BTreeSet::new();
    let mut out = vec![None; objects.len()];
    for (_, turn, at) in turns {
        match turn {
            Turn::Opens => {
                open.insert(at);
            }
            Turn::Shuts => {
                open.remove(&at);
            }
            Turn::Asks => {
                let Some((Some(own), tall)) = objects.get(at) else {
                    continue;
                };
                let after = by_start.partition_point(|(x, _)| *x <= middle(*own).0);
                let round = [open.range(..after).next_back(), open.range(after..).next()];
                let mut nearest: Option<(f64, usize)> = None;
                for rank in round.into_iter().flatten() {
                    let line = by_start.get(*rank).and_then(|(_, at)| lines.get(*at));
                    let Some((line, bounds, size)) = line else {
                        continue;
                    };
                    let gap = (bounds.0 - own.2).max(own.0 - bounds.2).max(0.0);
                    let fits = gap <= *size && own.3 - own.1 <= tall * (bounds.3 - bounds.1);
                    if fits && nearest.is_none_or(|(least, _)| gap < least) {
                        nearest = Some((gap, *line));
                    }
                }
                if let Some(slot) = out.get_mut(at) {
                    *slot = nearest.map(|(_, line)| line);
                }
            }
        }
    }
    out
}

/// A page's lines as they are read.
struct Leaf<'a> {
    page: u32,
    reader: Reader<'a>,
    /// [`Sheets::lines`] and [`Sheets::cells`].
    lines: &'a mut Vec<Line>,
    cells: &'a mut BTreeMap<Frame, Cells>,
    fills: &'a [Fill],
    /// The line of the page's text each of its characters is on.
    sources: Vec<&'a TextLine>,
}

impl Leaf<'_> {
    /// Reads `lines`, and says where in [`Sheets::lines`] they are.
    fn lines<'l>(&mut self, lines: impl Iterator<Item = &'l TextLine>, kept: bool) -> Range<usize> {
        let from = self.lines.len();
        for line in lines {
            self.lines.push(Line::read(&mut self.reader, line, kept));
        }
        from..self.lines.len()
    }

    /// Reads what the cells of `table` hold, whose characters are the page's at
    /// `places`, cell after cell.
    fn table(&mut self, table: &InferredTable, places: &[usize]) {
        let mut rest = places;
        let mut units = Vec::with_capacity(table.cells.len());
        for cell in &table.cells {
            let (own, after) = rest.split_at(cell.chars.len().min(rest.len()));
            units.push(self.cell(cell, own));
            rest = after;
        }
        let cells = Cells {
            units,
            shaded: shaded_rows(table, self.fills),
            ruled: table.header == HeaderEvidence::RuleBeneath,
        };
        self.cells
            .insert(frame(self.page, table.bounds.bounds()), cells);
    }

    fn cell(&mut self, cell: &InferredCell, places: &[usize]) -> Vec<Unit> {
        let mut units = Vec::new();
        let mut from = 0usize;
        for nested in &cell.tables {
            units.extend(self.text(cell, from..nested.chars.start, places));
            let own = places.get(nested.chars.clone()).unwrap_or_default();
            self.table(&nested.table, own);
            let bounds = nested.table.bounds.bounds();
            units.push(Unit::Table(frame(self.page, bounds)));
            from = nested.chars.end;
        }
        units.extend(self.text(cell, from..cell.chars.len(), places));
        units
    }

    /// Reads the characters `range` of `cell`, a line of the page at a time.
    fn text(&mut self, cell: &InferredCell, range: Range<usize>, places: &[usize]) -> Option<Unit> {
        let starts = cell.line_starts.as_slice();
        let from = starts.partition_point(|at| *at <= range.start);
        let to = starts.partition_point(|at| *at < range.end);
        let cuts = starts.get(from..to).unwrap_or_default().iter().copied();
        let mut start = range.start;
        let mut lines = Vec::new();
        for end in cuts.chain([range.end]) {
            let source = places.get(start).and_then(|at| self.sources.get(*at));
            let chars = cell.chars.get(start..end).filter(|chars| !chars.is_empty());
            lines.extend(source.zip(chars).map(|(source, chars)| TextLine {
                chars: chars.to_vec(),
                text: String::new(),
                quad: source.quad,
                wmode: source.wmode,
                rtl: source.rtl,
                size: source.size,
            }));
            start = end;
        }
        if lines.is_empty() {
            return None;
        }
        Some(Unit::Text(Text {
            lines: self.lines(lines.iter(), true),
            images: Vec::new(),
            flow: (false, 0, None),
            from: (0, 0),
            among: false,
        }))
    }
}

/// The lines that stand on one row, read along it.
#[derive(Debug)]
struct Row {
    atoms: Vec<Atom>,
    bounds: Bounds,
    /// Which way it runs, and from its foot to its top, up from that.
    along: (f64, f64),
    rise: (f64, f64),
    /// How tall the line that says the most of it is, and the size of it.
    height: f64,
    size: f64,
    /// Whether it is a formula set apart from the text.
    apart: bool,
    /// The blocks of the order its first and its last line are in, and the
    /// blocks of the page's text those are.
    blocks: (usize, usize),
    from: (usize, usize),
}

impl Row {
    /// Whether `below`, read after this in one flow, goes on with its paragraph.
    fn goes_on(&self, below: &Row) -> bool {
        // One way, to some six degrees.
        let turn = self.along.0 * below.along.0 + self.along.1 * below.along.1;
        let one = self.blocks.1 == below.blocks.0 || self.from.1 == below.from.0;
        if self.apart || below.apart || !one || turn < 0.995 {
            return false;
        }
        let gap = (self.rise.0 - below.rise.1).max(below.rise.0 - self.rise.1);
        let height = self.height.max(self.size).max(1.0);
        let (small, large) = (self.size.min(below.size), self.size.max(below.size));
        gap <= height * BLOCK_GAP_LINES && small >= large * BLOCK_SIZE_RATIO
    }

    /// Whether what `bounds` enclose stands between this and `below`: over or
    /// under one of them, and on neither.
    fn parted_from(&self, below: &Row, bounds: Bounds) -> bool {
        let over = |row: &Row| row.bounds.0 < bounds.2 && bounds.0 < row.bounds.2;
        let on = |row: &Row| share_a_row(row.bounds, bounds);
        !(on(self) || on(below)) && (over(self) || over(below))
    }
}

/// The pages as they are written.
struct Writer<'a> {
    drawn: &'a Drawn,
    lines: &'a mut Vec<Line>,
    tables: BTreeMap<Frame, Table>,
    alts: &'a BTreeMap<usize, String>,
    /// The formulas written, in [`Drawn::formulas`].
    formulas: BTreeSet<usize>,
}

/// Blocks of text one flow of a page holds one after another, and what stands
/// among them.
#[derive(Default)]
struct Run {
    texts: Vec<Text>,
    /// Blocks no order was found for, and images, each by how many of `texts`
    /// are before it.
    among: Vec<(usize, Text)>,
    images: Vec<(usize, usize)>,
}

impl Writer<'_> {
    /// `units`, a page's or a cell's, as blocks.
    fn blocks(&mut self, units: Vec<Unit>) -> Vec<ExportBlock> {
        let mut out = Vec::new();
        let mut run = Run::default();
        for unit in units {
            match unit {
                Unit::Text(text) if text.among => run.among.push((run.texts.len(), text)),
                Unit::Text(text) => {
                    if run.texts.last().is_some_and(|last| last.flow != text.flow) {
                        self.end(&mut run, &mut out);
                    }
                    run.texts.push(text);
                }
                Unit::Image(at) => run.images.push((run.texts.len(), at)),
                Unit::Table(frame) => {
                    self.end(&mut run, &mut out);
                    // A part of a table that began on a page before is that
                    // page's.
                    let table = self.tables.remove(&frame);
                    out.extend(table.and_then(|table| self.table(table)));
                }
            }
        }
        self.end(&mut run, &mut out);
        out
    }

    fn image(&self, at: usize) -> ExportImage {
        ExportImage {
            alt: self.alts.get(&at).cloned(),
            placements: self
                .drawn
                .images
                .get(at)
                .map(|image| image.at)
                .into_iter()
                .collect(),
        }
    }

    /// `table` as a block; none where no cell of it holds anything.
    fn table(&mut self, table: Table) -> Option<ExportBlock> {
        let cells = table.cells.into_iter().map(|(cell, units)| ExportCell {
            row: cell.row,
            column: cell.column,
            row_span: cell.row_span,
            col_span: cell.col_span,
            header: cell.row < table.headed,
            blocks: self.blocks(units),
        });
        let cells: Vec<ExportCell> = cells.collect();
        let holds = cells.iter().any(|cell| !cell.blocks.is_empty());
        holds.then_some(ExportBlock::Table {
            cells,
            rows: table.rows,
            columns: table.columns,
            inferred: true,
        })
    }

    /// Writes the paragraphs of `run`, and what stands among them: a block no
    /// order was found for, and an image that stands beside the rows of a
    /// paragraph, after the one they stand in, and an image that stands between
    /// two rows there.
    fn end(&mut self, run: &mut Run, out: &mut Vec<ExportBlock>) {
        let run = std::mem::take(run);
        let rows = self.rows(&run.texts);
        let mut images = self.images_among(&run, &rows).into_iter().peekable();
        let mut among = run.among.into_iter().peekable();
        let mut open: Vec<Row> = Vec::new();
        let mut beside: Vec<usize> = Vec::new();
        for (at, row) in rows.into_iter().enumerate() {
            let mut here = Vec::new();
            while let Some((_, image)) = images.next_if(|(before, _)| *before <= at) {
                here.push(image);
            }
            let above = open.last().filter(|above| above.goes_on(&row));
            let parted = above.is_none_or(|above| {
                let mut bounds = here
                    .iter()
                    .filter_map(|at| self.drawn.bounds(Atom::Image(*at)));
                bounds.any(|bounds| above.parted_from(&row, bounds))
            });
            beside.append(&mut here);
            if parted {
                self.paragraph(&mut open, out);
                out.extend(beside.drain(..).map(|at| self.alone(at)));
                while let Some((_, text)) = among.next_if(|(before, _)| *before <= row.blocks.0) {
                    self.unplaced(&text, out);
                }
            }
            open.push(row);
        }
        self.paragraph(&mut open, out);
        let images = beside.into_iter().chain(images.map(|(_, image)| image));
        out.extend(images.map(|at| self.alone(at)));
        for (_, text) in among {
            self.unplaced(&text, out);
        }
    }

    /// The images of `run`, each by the row of `rows` it stands before: the
    /// first of the block after it, or, of the block whose lines stand round it,
    /// the first whose middle is under its own.
    fn images_among(&self, run: &Run, rows: &[Row]) -> Vec<(usize, usize)> {
        let first = |block: usize| rows.partition_point(|row| row.blocks.0 < block);
        let images = run.images.iter();
        let mut out: Vec<(usize, usize)> = images
            .map(|(before, image)| (first(*before), *image))
            .collect();
        for (block, text) in run.texts.iter().enumerate() {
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

    /// An image that stands in no text, as a block.
    fn alone(&self, at: usize) -> ExportBlock {
        ExportBlock::Image {
            image: self.image(at),
            provenance: self.drawn.images_drawn(&[at], true),
        }
    }

    /// Writes a block no order was found for.
    fn unplaced(&mut self, text: &Text, out: &mut Vec<ExportBlock>) {
        let mut rows = self.rows(std::slice::from_ref(text));
        self.paragraph(&mut rows, out);
    }

    fn paragraph(&mut self, rows: &mut Vec<Row>, out: &mut Vec<ExportBlock>) {
        let mut text = Composer::default();
        for atom in rows.drain(..).flat_map(|row| row.atoms) {
            match atom {
                Atom::Piece(at) => text.piece(self.drawn, at),
                Atom::Image(at) => text.image(self.image(at), &[at]),
            }
        }
        if let Some(text) = text.finish(self.drawn, true) {
            self.formulas.extend(&text.formulas);
            out.push(text.block());
        }
    }

    /// The lines of `texts`, blocks of one flow, as the rows they stand on: a
    /// line is on the row of the ones before it where it shares a row with the
    /// one of them that says the most.
    fn rows(&mut self, texts: &[Text]) -> Vec<Row> {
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
                        rows.extend(self.row(std::mem::take(&mut open), most, texts));
                        most = 0;
                    }
                }
                open.push((block, line));
            }
        }
        rows.extend(self.row(open, most, texts));
        rows
    }

    /// `lines`, which stand on one row, as it: the one that says the `most` of
    /// it, with the others where they stand along it.
    fn row(&self, lines: Vec<(usize, Line)>, most: usize, texts: &[Text]) -> Option<Row> {
        let blocks = (lines.first()?.0, lines.last()?.0);
        let from = (
            texts.get(blocks.0).map_or(0, |text| text.from.0),
            texts.get(blocks.1).map_or(0, |text| text.from.1),
        );
        let (mut bounds, mut rise) = (lines.first()?.1.bounds, lines.first()?.1.rise);
        let mut apart = false;
        let mut main: Option<Line> = None;
        let mut beside: Vec<(f64, Vec<Atom>)> = Vec::new();
        for (at, (_, line)) in lines.into_iter().enumerate() {
            bounds = union(bounds, line.bounds);
            rise = (rise.0.min(line.rise.0), rise.1.max(line.rise.1));
            apart |= line.apart;
            if at == most {
                main = Some(line);
            } else {
                beside.push((middle(line.bounds).0, self.along(line).atoms));
            }
        }
        let mut main = main?;
        main.beside.append(&mut beside);
        let main = self.along(main);
        Some(Row {
            bounds,
            along: main.along,
            rise,
            height: main.rise.1 - main.rise.0,
            size: main.size,
            apart,
            blocks,
            from,
            atoms: main.atoms,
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
}

impl Line {
    /// What is left of it once it has been read: nothing.
    fn take(&mut self) -> Line {
        Line {
            atoms: std::mem::take(&mut self.atoms),
            beside: std::mem::take(&mut self.beside),
            ..*self
        }
    }

    /// Whether the two stand on one row, neither a formula set apart from it.
    fn shares_row(&self, other: &Line) -> bool {
        let across = self.across && other.across;
        across && !(self.apart || other.apart) && share_a_row(self.bounds, other.bounds)
    }
}

/// Whether half the height of the lower of two boxes, or more, is the other's
/// too.
fn share_a_row(a: Bounds, b: Bounds) -> bool {
    let low = (a.3 - a.1).min(b.3 - b.1);
    a.3.min(b.3) - a.1.max(b.1) >= low / 2.0
}
