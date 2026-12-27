//! Tables over a run of pages: the parts a page break cut a table into, joined
//! into one grid (`docs/design/table-reconstruction.md`, "Tables across
//! pages").
//!
//! [`crate::Document::tables`] reads each page of the run once, as
//! [`crate::Page::tables`] reads it, and holds a page back until every table
//! that begins on it has ended. A table the structure tree states is joined by
//! its element: the parts of one element on consecutive pages are one table. An
//! inferred one is joined by what the two pages show ([`Turn`]):
//!
//! - it is the last thing on its page, the furniture aside, and ends low on it;
//! - the other opens the next page, with nothing over it but furniture, a head
//!   of the page's own, or a line over the first table again: added to, as
//!   "Table 3 (continued)" adds to "Table 3", or under its label alone
//!   ([`Above`]);
//! - both have the same columns, counted in the same direction, on the same
//!   evidence;
//! - the second repeats the first's header rows ([`FirstRows::repeated_in`]),
//!   which are left out of the joined grid and kept beside it, or no ink sets
//!   its first row apart as a header of its own ([`striped`]);
//! - and there is a reason to have broken: the header is repeated, or the first
//!   page had no room left for the next row ([`Sheet::floor`]).
//!
//! # Furniture
//!
//! A line that stands at the same height on the page beside, reading the same
//! but for its digits, is the pages' and not the page's: a running head, a
//! page number, a line of a header block. The digits are folded a run at a
//! time, so page 9's number is page 10's. A line in the foot band well under
//! all above it is a foot whether or not the page beside has it, since a first
//! page often has none.
//!
//! # Every question is bounded
//!
//! Lines are matched between two pages by sorted sweeps
//! ([`crate::reading_order::within_reach`]) and by walking each down a tree of
//! letters ([`Said`]), what lies under a table is asked of a segment tree, and
//! what lies over one of a sorted list, so a turn costs the text and the tables
//! of the pages it reads, times a logarithm. What only one table's lines and
//! cells answer is asked once a table: trying one table against another
//! compares numbers alone, their columns' and those their cells are given
//! ([`Numbers`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;
use std::str::Chars;
use std::sync::OnceLock;

use tinker_pdf_content::Quad;

use super::{
    foot_of, highest_under, infer_tables, CellRuns, Centres, HeaderEvidence, Inference,
    InferredCell, InferredTable, InferredTables, Lines, Shape, StatedIndex, StatedTable,
    TableOptions, TableWarning, LATTICE_MERGE_EMS, TABLE_FOOT,
};
use crate::observe::{Fill, Observed};
use crate::reading_order::{numeral, within_reach, MARGIN_BAND};
use crate::{structure, Document, Page};

/// How near a table, in ems, a line in its page's head band is the table's own,
/// a caption or a heading, and how far under all above it a line in the foot
/// band is the page's foot: a caption stands within a line of its table, and a
/// head or a foot further off.
///
/// A page that begins with a table goes on with the one that the page before it
/// ended with, unless the table has a heading of its own:
///
/// ```
/// # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
/// # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for (at, row) in rows.iter().enumerate() {
/// #         let foot = top - 20.0 * (at + 1) as f64;
/// #         for (x, words) in [20, 140].into_iter().zip(row) {
/// #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
/// #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
/// #         }
/// #     }
/// #     drawn
/// # }
/// # let tables = |ems: f64| {
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     builder.add_base_font(b"F1", b"Helvetica");
/// #     let first = ruled(60.0, &[["Item", "Rate"], ["Water", "31.20"]]);
/// #     let second = ruled(170.0, &[["Item", "Rate"], ["Waste", "12.00"]]);
/// #     builder.add_page(300.0, 200.0, |page| page.raw(first.as_bytes()));
/// #     builder.add_page(300.0, 200.0, |page| {
/// #         page.text(b"F1", 10.0, 20.0, 172.0 + 10.0 * ems, "Waste and meters");
/// #         page.raw(second.as_bytes());
/// #     });
/// #     let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
/// #     let pages = document.tables(0..2, &tinker_pdf::TableOptions::default());
/// #     pages.map(|page| page.tables.len()).sum::<usize>()
/// # };
/// use tinker_pdf::tables::CAPTION_EMS;
///
/// // `tables` is how many there are of two pages, the second with a line so far over its table.
/// assert_eq!(tables(0.5 * CAPTION_EMS), 2);
/// assert_eq!(tables(1.3 * CAPTION_EMS), 1);
/// ```
pub const CAPTION_EMS: f64 = 1.5;

/// `(x0, y0, x1, y1)`.
type Bounds = (f64, f64, f64, f64);

/// A table's grid, labelled by where it came from.
#[derive(Clone, Debug)]
pub enum TableGrid {
    /// What the structure tree states.
    Stated(StatedTable),
    /// What this engine inferred from the pages' geometry.
    Inferred(InferredTable),
}

/// A table of a document ([`Document::tables`]): its grid, over every page it
/// lies on.
#[derive(Clone, Debug)]
pub struct DocumentTable {
    /// The whole grid, each part's rows after those of the part before it. A
    /// cell's rectangle and characters are its own page's, which
    /// [`DocumentTable::parts`] says; a stated cell that draws on two pages has
    /// the characters of both, and the rectangle of the first. The grid's own
    /// bounds are the first part's.
    ///
    /// An inferred grid's permutation gives each character's place in the
    /// stream of its own page.
    pub grid: TableGrid,
    /// Its place among all the tables of the page it begins on, from 0, as
    /// [`crate::Page::tables`] lists them.
    pub index: usize,
    /// What each page holds of it, in page order; never empty.
    pub parts: Vec<TablePart>,
}

/// What one page holds of a [`DocumentTable`].
#[derive(Clone, Debug)]
pub struct TablePart {
    /// The page, from 0.
    pub page: u32,
    /// Which rows of the joined grid it holds: for a stated table, from the
    /// first row with a cell that has text there to the last.
    pub rows: Range<usize>,
    /// Its rectangle on the page; `None` for a stated table that draws nothing
    /// there.
    pub bounds: Option<Quad>,
    /// The cells of the header rows it repeats, left out of the grid: their
    /// rows and columns are the part's own, from 0.
    pub repeated: Vec<InferredCell>,
}

/// One page of [`Document::tables`]: the tables that begin on it.
#[derive(Clone, Debug)]
pub struct TablePage {
    /// The page, from 0.
    pub index: u32,
    /// The tables that begin on it, in the order [`crate::Page::tables`] lists
    /// them: a part of a table that began on a page before is that page's.
    pub tables: Vec<DocumentTable>,
    /// What reading the page had to tolerate, as
    /// [`super::InferredTables::warnings`] says it.
    pub warnings: Vec<TableWarning>,
}

impl DocumentTable {
    /// The pages it lies on, from the first to one past the last.
    #[must_use]
    pub fn pages(&self) -> Range<u32> {
        let page = |part: Option<&TablePart>| part.map(|part| part.page);
        match (page(self.parts.first()), page(self.parts.last())) {
            (Some(first), Some(last)) => first..last.saturating_add(1),
            _ => 0..0,
        }
    }

    /// Puts `part`, which goes on with an inferred table and whose first
    /// `repeated` rows repeat its header, after the rows it has.
    fn join(&mut self, part: InferredTable, page: u32, repeated: usize) {
        let TableGrid::Inferred(grid) = &mut self.grid else {
            return;
        };
        // Row by row, and no span crosses out of the rows repeated: they are
        // the part's first cells.
        let leading = part.cells.iter().take_while(|cell| cell.row < repeated);
        let dropped = leading.count();
        let mut head = part.cells;
        let rest = head.split_off(dropped);
        let skipped = head.iter().map(|cell| cell.chars.len()).sum();
        grid.permutation
            .extend(part.permutation.into_iter().skip(skipped));
        let from = grid.rows;
        let place = |row: usize| from + row.saturating_sub(repeated);
        grid.cells.extend(rest.into_iter().map(|mut cell| {
            cell.row = place(cell.row);
            cell
        }));
        grid.rows += part.rows.saturating_sub(repeated);
        if grid.header == HeaderEvidence::None {
            // A header alone at the foot of its page: what the ink says of it
            // is what it says where the rows are under it.
            grid.header = if repeated > 0 {
                part.header
            } else {
                HeaderEvidence::FirstRow
            };
        }
        let rows = from..grid.rows;
        merge_warnings(&mut grid.warnings, part.warnings, |row| {
            (row >= repeated).then(|| place(row))
        });
        self.parts.push(TablePart {
            page,
            rows,
            bounds: Some(part.bounds),
            repeated: head,
        });
    }
}

/// Puts a part's warnings after its table's, each said once and the glyphs
/// they count added up; a row one names is where `place` puts it, and one of a
/// row it puts nowhere is left out with the row. The table may continue where
/// its last part may.
fn merge_warnings(
    into: &mut Vec<TableWarning>,
    part: Vec<TableWarning>,
    place: impl Fn(usize) -> Option<usize>,
) {
    into.retain(|warning| *warning != TableWarning::MayContinue);
    for warning in part {
        match warning {
            TableWarning::SpanNotRectangular { row, column } => {
                into.extend(place(row).map(|row| TableWarning::SpanNotRectangular { row, column }));
            }
            TableWarning::TextCrossesRule { chars } => {
                let said = into.iter_mut().find_map(|warning| match warning {
                    TableWarning::TextCrossesRule { chars } => Some(chars),
                    _ => None,
                });
                match said {
                    Some(said) => *said += chars,
                    None => into.push(TableWarning::TextCrossesRule { chars }),
                }
            }
            warning if into.contains(&warning) => {}
            warning => into.push(warning),
        }
    }
}

impl Document {
    /// The tables of `pages`, a page at a time and in page order: what
    /// [`crate::Page::tables`] answers for each — the ones its structure tree
    /// states, or else the ones inferred from what it draws — with a table a
    /// page break cut joined to its parts on the pages after it.
    ///
    /// A page is handed out once every table that begins on it has ended, which
    /// may be some pages further on, and each page is read once. A table is
    /// joined across the pages of the run alone: one that goes on past its end
    /// is cut there, and says that it may continue.
    ///
    /// With [`TableOptions::hide_structure`] every table is an inferred one, as
    /// [`crate::Page::inferred_tables`] has them.
    ///
    /// A table that goes on over the end of a page is one table, of the page
    /// that it begins on:
    ///
    /// ```
    /// # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
    /// # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
    /// #     let mut drawn = "0.5 w ".to_owned();
    /// #     for (at, row) in rows.iter().enumerate() {
    /// #         let foot = top - 20.0 * (at + 1) as f64;
    /// #         for (x, words) in [20, 140].into_iter().zip(row) {
    /// #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
    /// #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
    /// #         }
    /// #     }
    /// #     drawn
    /// # }
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.raw(ruled(60.0, &[["Item", "Rate"], ["Water", "31.20"]]).as_bytes());
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.raw(
    /// #         ruled(195.0, &[["Item", "Rate"], ["Waste", "12.00"], ["Meter", "4.80"]])
    /// #             .as_bytes(),
    /// #     );
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::tables::{DocumentTables, TableOptions};
    ///
    /// let mut pages: DocumentTables = document.tables(0..2, &TableOptions::default());
    /// let first = pages.next().ok_or("a page")?;
    /// assert_eq!((first.index, first.tables.len()), (0, 1));
    /// assert_eq!(first.tables[0].pages(), 0..2);
    /// let second = pages.next().ok_or("another")?;
    /// assert!(second.tables.is_empty() && pages.next().is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn tables(&self, pages: Range<u32>, options: &TableOptions) -> DocumentTables {
        let end = pages.end.min(self.page_count());
        DocumentTables {
            document: self.clone(),
            options: *options,
            next: pages.start,
            stated: structure::bind(&self.inner).map(StatedIndex::of),
            joined: Joiner::new(end),
        }
    }
}

/// The pages [`Document::tables`] reads, each with the tables that begin on
/// it: an iterator, so a document's tables are written out as they end rather
/// than held at once.
///
/// The first table of a document that may be long, for which no more of it is
/// read than there has to be:
///
/// ```
/// # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
/// # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for (at, row) in rows.iter().enumerate() {
/// #         let foot = top - 20.0 * (at + 1) as f64;
/// #         for (x, words) in [20, 140].into_iter().zip(row) {
/// #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
/// #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
/// #         }
/// #     }
/// #     drawn
/// # }
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(ruled(60.0, &[["Item", "Rate"], ["Water", "31.20"]]).as_bytes());
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(
/// #         ruled(195.0, &[["Item", "Rate"], ["Waste", "12.00"], ["Meter", "4.80"]])
/// #             .as_bytes(),
/// #     );
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::tables::{DocumentTables, TableOptions};
///
/// let mut pages: DocumentTables = document.tables(0..2, &TableOptions::default());
/// let first = loop {
///     let page = pages.next().ok_or("it has none")?;
///     if let Some(table) = page.tables.into_iter().next() {
///         break table;
///     }
/// };
/// assert_eq!(first.pages(), 0..2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct DocumentTables {
    document: Document,
    options: TableOptions,
    /// The next page to read.
    next: u32,
    /// The tables the structure tree states, where there is one.
    stated: Option<StatedIndex>,
    joined: Joiner,
}

/// The tables of a run of pages, joined as its pages are given to it, in order:
/// what [`DocumentTables`] hands out, for whoever reads the pages itself.
pub(crate) struct Joiner {
    /// The end of the run.
    end: u32,
    /// The pages read and not yet handed out, in page order.
    read: VecDeque<TablePage>,
    /// The tables of the last page read that may go on, in its order.
    open: Vec<Open>,
    /// What a turn reads of the last page but one, and of the last: nothing of
    /// a page whose tables the tree states.
    before: Option<Sheet>,
    here: Option<Sheet>,
}

/// A table that may go on overleaf.
struct Open {
    /// The page it begins on, and its place among that page's in
    /// [`TablePage::tables`].
    page: u32,
    table: usize,
    last: Last,
}

/// What the next page is asked for a table that may go on.
enum Last {
    /// The element of that place among the tree's tables.
    Stated(usize),
    /// What goes on with the table of that place on the last page read.
    Inferred(usize),
}

impl std::fmt::Debug for DocumentTables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentTables")
            .field("next", &self.next)
            .field("end", &self.joined.end)
            .field("held", &self.joined.read.len())
            .finish_non_exhaustive()
    }
}

impl Iterator for DocumentTables {
    type Item = TablePage;

    fn next(&mut self) -> Option<TablePage> {
        loop {
            if let Some(page) = self.joined.ended() {
                return Some(page);
            }
            if self.next >= self.joined.end {
                return self.joined.last();
            }
            let index = self.next;
            self.next += 1;
            match self.document.page(index) {
                Some(page) => self.read_page(&page),
                None => self.joined.skip(),
            }
        }
    }
}

impl DocumentTables {
    /// Reads `page`, and gives it to the joiner.
    fn read_page(&mut self, page: &Page) {
        let index = page.index();
        let hidden = self.options.hide_structure;
        let named = self.stated.as_ref().filter(|stated| stated.names(index));
        // Whether a tree that is hidden states a table here, as
        // `Page::inferred_tables` asks: of the page's text and not of the one
        // read with its artifacts kept.
        let states = |stated: &StatedIndex| hidden && !stated.read(index, &page.text()).is_empty();
        let states = named.is_some_and(states);
        let observed = Observed::read(page, hidden);
        let stated = named.filter(|_| !hidden);
        let found = stated.map(|stated| (stated, stated.read(index, &observed.text)));
        if let Some((stated, found)) = found.filter(|(_, found)| !found.is_empty()) {
            let lines = Lines::of(&observed.text);
            self.joined.turn(|joined, open| {
                joined.stated_page(stated, index, (found, &lines), open);
                None
            });
            return;
        }
        let found = infer_tables(&observed, page.crop_box(), states);
        self.joined.inferred(page, observed, found);
    }
}

impl Joiner {
    /// A run whose pages end at `end`.
    pub(crate) fn new(end: u32) -> Joiner {
        Joiner {
            end,
            read: VecDeque::new(),
            open: Vec::new(),
            before: None,
            here: None,
        }
    }

    /// The first page not handed out yet, once every table that begins on it
    /// has ended.
    pub(crate) fn ended(&mut self) -> Option<TablePage> {
        let first = self.read.front()?.index;
        let ended = self.open.iter().all(|open| open.page != first);
        ended.then(|| self.read.pop_front()).flatten()
    }

    /// The first page not handed out yet, of a run that ends here, and with it
    /// every table on it.
    pub(crate) fn last(&mut self) -> Option<TablePage> {
        self.open.clear();
        self.read.pop_front()
    }

    /// Turns past the next page of the run, which the document does not have.
    pub(crate) fn skip(&mut self) {
        self.turn(|_, _| None);
    }

    /// Turns to the next page of the run, which `read` puts the parts of the
    /// tables open at the foot of the last one from, and keeps the tables of;
    /// it answers what the next turn reads of the page, if it reads it.
    fn turn(&mut self, read: impl FnOnce(&mut Joiner, Vec<Open>) -> Option<Sheet>) {
        let open = std::mem::take(&mut self.open);
        let sheet = read(self, open);
        self.before = std::mem::replace(&mut self.here, sheet);
    }

    /// Reads the next page of the run, `page`, which one interpretation gave as
    /// `observed`, and whose tables were inferred from that as `found`.
    pub(crate) fn inferred(&mut self, page: &Page, observed: Observed, found: Inference) {
        let Inference { tables, shapes, em } = found;
        let sheet = Sheet::of(observed, page.crop_box(), &tables.tables, shapes, em);
        self.turn(|joined, open| {
            joined.inferred_page(page.index(), tables, &sheet, open);
            Some(sheet)
        });
    }

    /// Whether the page after `index` is one of the run.
    fn goes_past(&self, index: u32) -> bool {
        index.saturating_add(1) < self.end
    }

    /// Reads page `index`, whose tables `stated` states and are `found` on it,
    /// among its `lines`.
    fn stated_page(
        &mut self,
        stated: &StatedIndex,
        index: u32,
        (found, lines): (Vec<(usize, Vec<CellRuns>)>, &Lines),
        open: Vec<Open>,
    ) {
        let more = self.goes_past(index);
        let mut open: BTreeMap<usize, Open> =
            crate::sort::map(open.into_iter().filter_map(|open| match open.last {
                Last::Stated(table) => Some((table, open)),
                Last::Inferred(_) => None,
            }));
        let mut tables = Vec::new();
        for (at, (table, runs)) in found.into_iter().enumerate() {
            let begun = open.remove(&table).and_then(|open| {
                let place = (open.page, open.table);
                Some((place, held(&mut self.read, place)?))
            });
            let write = |grid: &mut StatedTable| {
                let (rows, bounds) = grid.write(runs, lines);
                TablePart {
                    page: index,
                    rows,
                    bounds,
                    repeated: Vec::new(),
                }
            };
            let place = match begun {
                Some((place, into)) => {
                    if let TableGrid::Stated(grid) = &mut into.grid {
                        let part = write(grid);
                        into.parts.push(part);
                    }
                    place
                }
                None => {
                    let mut grid = stated.grid(table);
                    let part = write(&mut grid);
                    tables.push(DocumentTable {
                        grid: TableGrid::Stated(grid),
                        index: at,
                        parts: vec![part],
                    });
                    (index, tables.len() - 1)
                }
            };
            if more && stated.table_names(table, index + 1) {
                self.open.push(Open {
                    page: place.0,
                    table: place.1,
                    last: Last::Stated(table),
                });
            }
        }
        self.read.push_back(TablePage {
            index,
            tables,
            warnings: Vec::new(),
        });
    }

    fn inferred_page(&mut self, index: u32, found: InferredTables, sheet: &Sheet, open: Vec<Open>) {
        let more = self.goes_past(index);
        // Which of the open tables each of the page's is a part of, by that
        // one's place, and how many of its rows repeat the header.
        let mut parts: Vec<Option<((u32, usize), usize)>> = vec![None; found.tables.len()];
        let open: Vec<(usize, (u32, usize))> = open
            .into_iter()
            .filter_map(|open| match open.last {
                Last::Inferred(at) => Some((at, (open.page, open.table))),
                Last::Stated(_) => None,
            })
            .collect();
        if let Some(before) = self.here.as_ref().filter(|_| !open.is_empty()) {
            let mut turn = Turn::of(self.before.as_ref(), before, sheet, &open, &found.tables);
            for (at, place) in open {
                let into = held(&mut self.read, place).map(|table| &table.grid);
                let Some(TableGrid::Inferred(grid)) = into else {
                    continue;
                };
                if let Some((part, repeated)) = turn.take_part(at, grid) {
                    if let Some(slot) = parts.get_mut(part) {
                        *slot = Some((place, repeated));
                    }
                }
            }
        }
        let mut tables = Vec::new();
        for (at, (table, part)) in found.tables.into_iter().zip(parts).enumerate() {
            let place = match part {
                Some((place, repeated)) => {
                    if let Some(into) = held(&mut self.read, place) {
                        into.join(table, index, repeated);
                    }
                    place
                }
                None => {
                    tables.push(DocumentTable {
                        index: at,
                        parts: vec![TablePart {
                            page: index,
                            rows: 0..table.rows,
                            bounds: Some(table.bounds),
                            repeated: Vec::new(),
                        }],
                        grid: TableGrid::Inferred(table),
                    });
                    (index, tables.len() - 1)
                }
            };
            if more && sheet.ends_low(at) {
                self.open.push(Open {
                    page: place.0,
                    table: place.1,
                    last: Last::Inferred(at),
                });
            }
        }
        self.read.push_back(TablePage {
            index,
            tables,
            warnings: found.warnings,
        });
    }
}

/// The table of `place`, its page and its place there, among the pages held.
fn held(read: &mut VecDeque<TablePage>, place: (u32, usize)) -> Option<&mut DocumentTable> {
    let at = read.partition_point(|page| page.index < place.0);
    let page = read.get_mut(at).filter(|page| page.index == place.0)?;
    page.tables.get_mut(place.1)
}

// ---------------------------------------------------------------------------
// The turn of a page
// ---------------------------------------------------------------------------

/// What a turn reads of a page whose tables were inferred: where its lines and
/// its images stand, and what its tables stand on.
struct Sheet {
    /// The page's median text size.
    em: f64,
    /// The `y` its head band is above, its foot band is under, and a table that
    /// may go on ends under.
    head: f64,
    foot: f64,
    low: f64,
    marks: Vec<Mark>,
    /// Its tables' rectangles, and the lines each stands on.
    tables: Vec<Bounds>,
    shapes: Vec<Shape>,
    fills: Vec<Fill>,
    /// Whether each table is striped, once it has been asked.
    stripes: Vec<OnceLock<bool>>,
}

/// A line of text, or an image, where it stands on its page.
struct Mark {
    bounds: Bounds,
    /// A line's text, each run of white space one space; none for an image.
    text: String,
    /// What it is matched by between two pages ([`folded`]).
    folded: String,
    /// The table that holds it, by its place on the page.
    table: Option<usize>,
}

impl Mark {
    /// Halfway up it: the height two marks are compared at.
    fn middle(&self) -> f64 {
        (self.bounds.1 + self.bounds.3) / 2.0
    }
}

/// What a line is matched by between two pages: its text with every run of
/// digits one `#`, and a page number alone, decimal or roman, `#`.
fn folded(text: &str) -> String {
    if numeral(text).is_some() {
        return "#".to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

impl Sheet {
    fn of(
        observed: Observed,
        frame: Bounds,
        tables: &[InferredTable],
        shapes: Vec<Shape>,
        em: f64,
    ) -> Sheet {
        let mut marks: Vec<Mark> = Vec::new();
        for line in observed.text.lines() {
            let words: Vec<&str> = line.text.split_whitespace().collect();
            if words.is_empty() || !line.quad.is_finite() {
                continue;
            }
            let text = words.join(" ");
            marks.push(Mark {
                bounds: line.quad.bounds(),
                folded: folded(&text),
                text,
                table: None,
            });
        }
        marks.extend(observed.images.iter().map(|image| Mark {
            bounds: *image,
            text: String::new(),
            // An image is matched by its size, which no line reads as.
            folded: format!("\u{0}{:.0} {:.0}", image.2 - image.0, image.3 - image.1),
            table: None,
        }));
        let tables: Vec<Bounds> = tables.iter().map(|table| table.bounds.bounds()).collect();
        let centre = |mark: &Mark| ((mark.bounds.0 + mark.bounds.2) / 2.0, mark.middle());
        let centres = Centres::at(marks.iter().map(|mark| Some(centre(mark))).collect());
        for (at, table) in tables.iter().enumerate() {
            for mark in centres.held(*table) {
                if let Some(mark) = marks.get_mut(mark) {
                    mark.table = mark.table.or(Some(at));
                }
            }
        }
        let (_, y0, _, y1) = frame;
        Sheet {
            em,
            head: y0.max(y1) - (y1 - y0).abs() * MARGIN_BAND,
            foot: foot_of(frame, MARGIN_BAND),
            low: foot_of(frame, TABLE_FOOT),
            marks,
            stripes: vec![OnceLock::new(); tables.len()],
            tables,
            shapes,
            fills: observed.fills,
        }
    }

    /// Whether the table of that place ends low enough on the page to go on.
    fn ends_low(&self, table: usize) -> bool {
        self.tables.get(table).is_some_and(|t| t.1 <= self.low)
    }

    /// Whether the table of that place is [`striped`]: asked of the page's
    /// fills once, however many tables it is tried against.
    fn striped(&self, table: usize) -> bool {
        let asked = self.stripes.get(table).zip(self.shapes.get(table));
        let striped = |shape: &Shape| striped(&shaded(shape, &self.fills));
        asked.is_some_and(|(told, shape)| *told.get_or_init(|| striped(shape)))
    }

    /// Which of the page's marks stand on one of `others` too, at the same
    /// height and reading the same but for their digits.
    fn furniture(&self, others: &[&Sheet]) -> Vec<bool> {
        let mut out = vec![false; self.marks.len()];
        for other in others {
            for at in self.matched(other, |mark| &mark.folded) {
                if let Some(slot) = out.get_mut(at) {
                    *slot = true;
                }
            }
        }
        out
    }

    /// The marks, by their places, that `other` has one with the same `key` as
    /// at the same height, to within half an em.
    fn matched(&self, other: &Sheet, key: impl Fn(&Mark) -> &str) -> Vec<usize> {
        let reach = self.em.min(other.em) / 2.0;
        let marks = self.marks.iter().enumerate();
        let queries = marks
            .map(|(at, mark)| (key(mark), mark.middle(), 0.0, at))
            .collect();
        let points = other.marks.iter();
        let points = points.map(|mark| (key(mark), mark.middle(), 0.0)).collect();
        within_reach(queries, points, (reach, 0.0))
    }

    /// Which of the page's tables are furniture beside `other`: a block of its
    /// header or its footer, whose every line `other` has at the same height
    /// reading the same, the digits of one line aside.
    fn furniture_tables(&self, other: &Sheet) -> Vec<bool> {
        // Of the lines each table holds: how many, how many `other` has but
        // for their digits, and how many as they are.
        let mut held = vec![(0usize, 0usize, 0usize); self.tables.len()];
        let table = |at: usize| self.marks.get(at).and_then(|mark| mark.table);
        for at in 0..self.marks.len() {
            if let Some(count) = table(at).and_then(|table| held.get_mut(table)) {
                count.0 += 1;
            }
        }
        for at in self.matched(other, |mark| &mark.folded) {
            if let Some(count) = table(at).and_then(|table| held.get_mut(table)) {
                count.1 += 1;
            }
        }
        for at in self.matched(other, |mark| &mark.text) {
            if let Some(count) = table(at).and_then(|table| held.get_mut(table)) {
                count.2 += 1;
            }
        }
        held.into_iter()
            .map(|(lines, alike, same)| lines > 0 && alike == lines && same + 1 >= lines)
            .collect()
    }

    /// How low the body of the page reaches: the foot of its lowest line,
    /// image or table, `furniture` and `tables` saying which of its marks and
    /// its tables are furniture. A line in the foot band well under all above
    /// it is the page's foot, and is no body.
    fn floor(&self, furniture: &[bool], tables: &[bool]) -> Option<f64> {
        let marks = self.marks.iter().zip(furniture);
        let mut body: Vec<(f64, f64)> = marks
            .filter(|(mark, furniture)| mark.table.is_none() && !**furniture)
            .map(|(mark, _)| (mark.bounds.3, mark.bounds.1))
            .collect();
        let tables = self.tables.iter().zip(tables);
        body.extend(
            tables
                .filter(|(_, furniture)| !**furniture)
                .map(|(table, _)| (table.3, table.1)),
        );
        crate::sort::by(&mut body, |a, b| b.0.total_cmp(&a.0));
        let mut floor: Option<f64> = None;
        for (top, bottom) in body {
            let apart = floor.is_none_or(|floor| floor - top > CAPTION_EMS * self.em);
            if !(apart && top <= self.foot) {
                floor = Some(floor.map_or(bottom, |floor| floor.min(bottom)));
            }
        }
        floor
    }
}

/// The turn from one page to the next: what the two say, and the page before
/// them, of which tables go on.
struct Turn<'a> {
    here: &'a Sheet,
    after: &'a Sheet,
    /// The smaller of the two pages' median text sizes.
    em: f64,
    /// Which tables of the first page are furniture.
    furniture: Vec<bool>,
    /// Which tables of the first page nothing stands under but furniture and
    /// what lies in its foot band, each low enough to go on; and which nothing
    /// else but a line as near as a caption, "continued overleaf".
    last: Vec<bool>,
    noted: Vec<bool>,
    /// The top of the highest of what stands under each, furniture aside.
    under: Vec<Option<f64>>,
    /// How low a page's body reaches, on the lowest of the three.
    floor: Option<f64>,
    /// The tables of the second page that open it, none of them furniture, in
    /// its order: `None` once a table of the first page has taken one.
    openers: Vec<Option<Opener<'a>>>,
    /// The most rows any of them has.
    longest: usize,
    numbers: Numbers,
}

/// A table of the second page of a turn, with nothing over it that parts it
/// from the page before.
struct Opener<'a> {
    /// Its place on its page.
    at: usize,
    table: &'a InferredTable,
    rows: FirstRows,
    /// How tall its first row is.
    height: f64,
}

impl<'a> Opener<'a> {
    fn of(at: usize, table: &'a InferredTable, numbers: &mut Numbers) -> Opener<'a> {
        let (_, bottom, _, top) = table.bounds.bounds();
        // The first row ends where the highest cell that starts under it
        // begins.
        let below = table.cells.iter().filter(|cell| cell.row > 0);
        let next = below.map(|cell| cell.quad.bounds().3);
        Opener {
            at,
            table,
            rows: numbers.first_rows(table, table.rows),
            height: top - next.max_by(f64::total_cmp).unwrap_or(bottom),
        }
    }
}

impl<'a> Turn<'a> {
    /// The turn from `here` to `after`, whose tables are `tables`; `before` is
    /// the page before `here`, and `open` the places of the tables of `here`
    /// that may go on.
    fn of<T>(
        before: Option<&'a Sheet>,
        here: &'a Sheet,
        after: &'a Sheet,
        open: &[(usize, T)],
        tables: &'a [InferredTable],
    ) -> Turn<'a> {
        let beside =
            |other: &'a Sheet| -> Vec<&'a Sheet> { before.into_iter().chain([other]).collect() };
        let marks_here = here.furniture(&beside(after));
        let marks_after = after.furniture(&beside(here));
        let (furniture_here, furniture_after) =
            (here.furniture_tables(after), after.furniture_tables(here));

        let marks = here.marks.iter().zip(&marks_here);
        let body: Vec<Bounds> = marks
            .filter(|(_, furniture)| !**furniture)
            .map(|(mark, _)| mark.bounds)
            .collect();
        let over: Vec<Bounds> = body.iter().copied().filter(|m| m.3 > here.foot).collect();
        // Whether each table ends its page, asked of what stands under it by
        // more than `by`.
        let ends = |by: f64| -> Vec<bool> {
            let tables = here.tables.iter().map(|t| (t.0, t.1 - by, t.2, t.3));
            let tables: Vec<Bounds> = tables.collect();
            let under = highest_under(&tables, &over).into_iter().zip(&here.tables);
            under
                .map(|(under, t)| t.1 <= here.foot || (t.1 <= here.low && under.is_none()))
                .collect()
        };

        let floors = [
            before.and_then(|before| {
                before.floor(&before.furniture(&[here]), &before.furniture_tables(here))
            }),
            here.floor(&marks_here, &furniture_here),
            after.floor(&marks_after, &furniture_after),
        ];

        let open: Vec<usize> = open.iter().map(|(at, _)| *at).collect();
        let above = Above::of(here, after, &marks_after, &furniture_after, &open);
        let mut numbers = Numbers::default();
        let openers: Vec<Option<Opener>> = tables
            .iter()
            .zip(&furniture_after)
            .enumerate()
            .filter(|(_, (table, furniture))| !**furniture && !above.parts(table.bounds.bounds().3))
            .map(|(at, (table, _))| Some(Opener::of(at, table, &mut numbers)))
            .collect();
        let rows = openers.iter().flatten().map(|opener| opener.table.rows);
        Turn {
            here,
            after,
            em: here.em.min(after.em),
            last: ends(0.0),
            noted: ends(CAPTION_EMS * here.em),
            under: highest_under(&here.tables, &body),
            floor: floors.into_iter().flatten().min_by(f64::total_cmp),
            furniture: furniture_here,
            longest: rows.max().unwrap_or(0),
            openers,
            numbers,
        }
    }

    /// The next part of `table`, the first page's of place `at` with the rows
    /// of the pages before it, by its place on the second; and how many of its
    /// rows repeat the header. It is the first table left that fits — of tables
    /// set side by side, the one in its place — and is left to no other.
    fn take_part(&mut self, at: usize, table: &InferredTable) -> Option<(usize, usize)> {
        let is = |flags: &[bool]| flags.get(at).copied().unwrap_or(false);
        if !is(&self.noted) || is(&self.furniture) {
            return None;
        }
        let rows = self.numbers.first_rows(table, self.longest);
        let (place, repeated) = self
            .openers
            .iter()
            .enumerate()
            .find_map(|(place, opener)| {
                let repeated = self.goes_on((at, table, &rows), opener.as_ref()?)?;
                Some((place, repeated))
            })?;
        let taken = self.openers.get_mut(place).and_then(Option::take)?;
        Some((taken.at, repeated))
    }

    /// Whether `b` goes on with `a`, a table of the first page by its place
    /// there and its first rows; and how many of `b`'s rows repeat its header.
    fn goes_on(
        &self,
        (at, a, rows): (usize, &InferredTable, &FirstRows),
        b: &Opener,
    ) -> Option<usize> {
        let alike = a.evidence == b.table.evidence
            && a.right_to_left == b.table.right_to_left
            && a.columns == b.table.columns
            && self.same_columns(at, b.at);
        if !alike {
            return None;
        }
        let apart = matches!(
            a.header,
            HeaderEvidence::FillBeneath | HeaderEvidence::RuleBeneath
        );
        let repeated = rows.repeated_in(&b.rows, apart);
        if repeated > 0 {
            // A second copy of the table's first rows and nothing else is no
            // part of it.
            return (repeated < b.table.rows).then_some(repeated);
        }
        let own_header = match b.table.header {
            HeaderEvidence::RuleBeneath => true,
            HeaderEvidence::FillBeneath => !self.here.striped(at) && !self.after.striped(b.at),
            _ => false,
        };
        let last = self.last.get(at).copied().unwrap_or(false);
        (last && !own_header && self.room(at) < b.height - self.em / 100.0).then_some(0)
    }

    /// Whether the two have the same columns: as many lines, each as far from
    /// the first to within [`LATTICE_MERGE_EMS`]. The tables may stand further
    /// left or right on their pages, as a two-sided book's do.
    fn same_columns(&self, a: usize, b: usize) -> bool {
        let (Some(a), Some(b)) = (self.here.shapes.get(a), self.after.shapes.get(b)) else {
            return false;
        };
        let (Some(first), Some(other)) = (a.edges.first(), b.edges.first()) else {
            return false;
        };
        let reach = LATTICE_MERGE_EMS * self.em;
        a.edges.len() == b.edges.len()
            && a.edges
                .iter()
                .zip(&b.edges)
                .all(|(x, y)| ((x - first) - (y - other)).abs() <= reach)
    }

    /// How much room the first page had for another row of its table of place
    /// `at`: down to what stands under it there, or else to where the lowest
    /// body of the pages around the turn ends. A row it had no room for is
    /// taller, by more than the hundredth of an em two pages' coordinates may
    /// round apart.
    fn room(&self, at: usize) -> f64 {
        let foot = self.here.tables.get(at).map_or(0.0, |table| table.1);
        let under = self.under.get(at).copied().flatten();
        under.or(self.floor).map_or(0.0, |limit| foot - limit)
    }
}

/// A number for each kind of cell the tables of a turn have in their first
/// rows: two cells of one column, the same spans and the same text, white space
/// aside, have one number, so two tables' rows are compared with neither's text
/// read again.
#[derive(Default)]
struct Numbers(BTreeMap<(usize, usize, usize, String), usize>);

impl Numbers {
    /// The first `rows` rows of `table`.
    fn first_rows(&mut self, table: &InferredTable, rows: usize) -> FirstRows {
        let cells = table.cells.iter().take_while(|cell| cell.row < rows);
        FirstRows {
            rows: table.rows.min(rows),
            cells: cells.map(|cell| self.cell(cell)).collect(),
        }
    }

    fn cell(&mut self, cell: &InferredCell) -> FirstCell {
        let text: String = cell.text.split_whitespace().collect();
        let letter = text.chars().any(char::is_alphabetic);
        let next = self.0.len();
        let kind = (cell.column, cell.row_span, cell.col_span, text);
        FirstCell {
            row: cell.row,
            end: cell.row.saturating_add(cell.row_span),
            number: *self.0.entry(kind).or_insert(next),
            letter,
        }
    }
}

/// A table's first rows as they are compared with another's.
struct FirstRows {
    rows: usize,
    /// Their cells, row by row.
    cells: Vec<FirstCell>,
}

/// One cell of [`FirstRows`].
#[derive(PartialEq)]
struct FirstCell {
    /// Its row, and the one after the last it reaches.
    row: usize,
    end: usize,
    /// Its kind's ([`Numbers`]).
    number: usize,
    /// Whether it holds a letter.
    letter: bool,
}

impl FirstRows {
    /// How many of `other`'s first rows repeat these: their cells the same in
    /// place, spans and text, as far down as a row no span crosses out of. The
    /// rows between two such are one, and hold a letter, or are the head of a
    /// table whose first row the ink sets `apart`: a row of zeros is not a
    /// header.
    fn repeated_in(&self, other: &FirstRows, apart: bool) -> usize {
        let both = self.cells.iter().zip(&other.cells);
        let alike = both.take_while(|(a, b)| a == b).count();
        // The rows either has no cell of its own in, and as many as both have.
        let same = |rows: &FirstRows| rows.cells.get(alike).map_or(rows.rows, |cell| cell.row);
        let same = same(self).min(same(other));
        let (mut rows, mut reach, mut letters) = (0usize, 0usize, false);
        let header = |rows: usize, letters: bool| letters || (rows == 0 && apart);
        for cell in self.cells.iter().take_while(|cell| cell.row < same) {
            if cell.row >= reach && cell.row > rows {
                if !header(rows, letters) {
                    return rows;
                }
                (rows, letters) = (cell.row, false);
            }
            reach = reach.max(cell.end);
            letters |= cell.letter;
        }
        if reach <= same && header(rows, letters) {
            same
        } else {
            rows
        }
    }
}

/// What stands over the tables of a page and parts them from the page before:
/// each line and image that is not furniture, nor held by a table, nor a line
/// over the last page's table added to, or under its label. One in the head
/// band that the page before has nothing in the place of is the page's own
/// head, and parts the tables it stands near alone, as a caption does.
struct Above {
    /// Each one's middle, from the highest, with the lowest foot of it and
    /// those over it: no foot at all where it parts whatever it stands over.
    marks: Vec<(f64, f64)>,
    /// The highest foot of a table that is not furniture.
    tables: f64,
    /// How near a head is a caption.
    near: f64,
    /// How far a table's foot may lie over the next one's top and still be
    /// beside it.
    slack: f64,
}

impl Above {
    fn of(
        here: &Sheet,
        after: &Sheet,
        furniture: &[bool],
        furniture_tables: &[bool],
        open: &[usize],
    ) -> Above {
        // The lines over a table that may go on, which one overleaf may add
        // to, and their labels: its caption, and the page's heads.
        let tops = open.iter().filter_map(|at| here.tables.get(*at));
        let top = tops.map(|table| table.3).min_by(f64::total_cmp);
        let mut said = Said::default();
        for mark in &here.marks {
            if mark.table.is_none() && top.is_some_and(|top| mark.middle() > top) {
                said.add(&mark.text);
                said.add(label(&mark.text).unwrap_or_default());
            }
        }
        let replaced = replaced(here, after);
        let mut marks: Vec<(f64, f64)> = Vec::new();
        for (at, mark) in after.marks.iter().enumerate() {
            let passes = mark.table.is_some()
                || furniture.get(at).copied().unwrap_or(false)
                || said.begins(&mark.text);
            if passes {
                continue;
            }
            let head = mark.bounds.1 >= after.head && !replaced.contains(&at);
            let foot = if head {
                mark.bounds.1
            } else {
                f64::NEG_INFINITY
            };
            marks.push((mark.middle(), foot));
        }
        crate::sort::by(&mut marks, |a, b| b.0.total_cmp(&a.0));
        let mut lowest = f64::INFINITY;
        for (_, foot) in &mut marks {
            lowest = lowest.min(*foot);
            *foot = lowest;
        }
        let tables = after.tables.iter().zip(furniture_tables);
        Above {
            marks,
            tables: tables
                .filter(|(_, furniture)| !**furniture)
                .map(|(table, _)| table.1)
                .fold(f64::NEG_INFINITY, f64::max),
            near: CAPTION_EMS * after.em,
            slack: after.em / 2.0,
        }
    }

    /// Whether something stands between the head of the page and a table whose
    /// top is `top`. What stands beside the table, in another whose rows are
    /// level with its own, is not over it.
    fn parts(&self, top: f64) -> bool {
        let over = self.marks.partition_point(|(middle, _)| *middle > top);
        let foot = over.checked_sub(1).and_then(|last| self.marks.get(last));
        self.tables >= top - self.slack || foot.is_some_and(|(_, foot)| *foot < top + self.near)
    }
}

/// The marks of `after`, by their places, that `here` has another in the place
/// of: at the same height, with an edge or a centre in common, each to within
/// half an em. A title set where the last page's was, reading otherwise, is
/// another thing's.
fn replaced(here: &Sheet, after: &Sheet) -> BTreeSet<usize> {
    let reach = here.em.min(after.em) / 2.0;
    let free = |mark: &&Mark| mark.table.is_none();
    // Each of the three by its own key, a centre as the middle of the two
    // edges.
    let places = |mark: &Mark| {
        let (x0, _, x1, _) = mark.bounds;
        [(0u8, x0), (1, x1), (2, (x0 + x1) / 2.0)]
    };
    let mut queries = Vec::new();
    for (at, mark) in after.marks.iter().enumerate() {
        if free(&mark) && mark.bounds.1 >= after.head {
            queries.extend(places(mark).map(|(key, x)| (key, mark.middle(), x, at)));
        }
    }
    let marks = here.marks.iter().filter(free);
    let points = marks
        .flat_map(|mark| places(mark).map(|(key, x)| (key, mark.middle(), x)))
        .collect();
    crate::sort::set(within_reach(queries, points, (reach, reach)))
}

/// What a line is labelled: its words up to the first that holds a digit, with
/// that one and without what follows the number, as "Table 3" is of "Table 3.
/// Goods by weight". `None` for a line that holds no digit.
fn label(text: &str) -> Option<&str> {
    let digit = text.find(|c: char| c.is_ascii_digit())?;
    let rest = text.get(digit..)?;
    let word = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let end = digit + word;
    Some(
        text.get(..end)?
            .trim_end_matches(|c: char| !c.is_alphanumeric()),
    )
}

/// The lines a page has over a table that may go on, and their labels, as a
/// tree of their letters: a line of the next page is walked down it once,
/// however many of them begin as it does.
#[derive(Default)]
struct Said {
    /// Each letter by what comes before it, a number for what that and the
    /// letter make. Nothing yet is 0.
    letters: BTreeMap<(usize, char), usize>,
    /// The ones that are the whole of a line.
    lines: BTreeSet<usize>,
}

impl Said {
    /// A line with no letter is a number or a rule of dashes, and none another
    /// could go on with.
    fn add(&mut self, line: &str) {
        if !line.chars().any(char::is_alphabetic) {
            return;
        }
        let mut at = 0;
        for letter in line.chars() {
            let next = self.letters.len() + 1;
            at = *self.letters.entry((at, letter)).or_insert(next);
        }
        self.lines.insert(at);
    }

    /// Whether `text` begins with the whole of one of the lines, ending there
    /// or at the end of a word or a number: "Table 3 (continued)" goes on with
    /// "Table 3", and "Table 31" and "Table 3.1" do not.
    fn begins(&self, text: &str) -> bool {
        let mut at = 0;
        let mut rest = text.chars();
        while let Some(letter) = rest.next() {
            let Some(next) = self.letters.get(&(at, letter)) else {
                return false;
            };
            at = *next;
            if self.lines.contains(&at) && ends_a_word(rest.clone()) {
                return true;
            }
        }
        false
    }
}

/// Whether a word or a number that `rest` comes after ends there: a stop, a
/// comma, a dash or a stroke with a digit after it is a number's own.
fn ends_a_word(mut rest: Chars<'_>) -> bool {
    match rest.next() {
        None => true,
        Some('.' | ',' | '/' | '-' | '\u{2010}' | '\u{2011}' | '\u{2013}') => {
            !rest.next().is_some_and(|c| c.is_ascii_digit())
        }
        Some(next) => !next.is_alphanumeric(),
    }
}

/// How many of the first rows of a ruled table the ink sets apart as its header,
/// `shaded` its rows, those of all its parts, and `ruled` whether a heavier rule
/// is under the first ([`HeaderEvidence::RuleBeneath`]): the rows shaded over one
/// that is not, where they are no more than half of all, rounded up, and the
/// shading is no stripe down them ([`striped`]), or else the first where it is
/// `ruled`.
pub(crate) fn headed(shaded: &[bool], ruled: bool) -> usize {
    let first = shaded.iter().take_while(|shaded| **shaded).count();
    let head = 1..=shaded.len().div_ceil(2);
    if head.contains(&first) && first < shaded.len() && !striped(shaded) {
        return first;
    }
    usize::from(ruled)
}

/// Which rows of `table`, a ruled one, `fills` shade.
pub(crate) fn shaded_rows(table: &InferredTable, fills: &[Fill]) -> Vec<bool> {
    let shape = Shape::of(table);
    let shaded = shaded(&shape, fills);
    let mut out = vec![None; table.rows];
    for cell in &table.cells {
        let top = cell.quad.bounds().3;
        let band = shape.rows.partition_point(|line| *line > top);
        if let Some(slot) = out.get_mut(cell.row) {
            *slot = shaded.get(band).copied();
        }
    }
    // A row no cell starts in is of the one above it.
    let mut above = false;
    let rows = out.into_iter().map(|row| {
        above = row.unwrap_or(above);
        above
    });
    rows.collect()
}

impl Shape {
    /// The lines the cells of `table`, a ruled one, stand between.
    fn of(table: &InferredTable) -> Shape {
        let frames = || table.cells.iter().map(|cell| cell.quad.bounds());
        let mut edges: Vec<f64> = frames().flat_map(|(x0, _, x1, _)| [x0, x1]).collect();
        crate::sort::by(&mut edges, f64::total_cmp);
        edges.dedup();
        let mut rows: Vec<f64> = frames().flat_map(|(_, y0, _, y1)| [y0, y1]).collect();
        crate::sort::by(&mut rows, |a, b| b.total_cmp(a));
        rows.dedup();
        Shape { edges, rows }
    }
}

/// Whether the shading of a ruled table, whose rows are `shaded` or not, is a
/// stripe down its rows rather than its header's: under the first row, one row is
/// shaded and the next is not, or the other way about, twice or more.
fn striped(shaded: &[bool]) -> bool {
    let under_first = shaded.get(1..).unwrap_or_default();
    let changes = under_first.windows(2);
    changes.filter(|pair| pair.first() != pair.last()).count() >= 2
}

/// Which rows of the ruled table that stands on `shape` are shaded: those a fill
/// lies under the middle of each slot of.
fn shaded(shape: &Shape, fills: &[Fill]) -> Vec<bool> {
    let middles = |lines: &[f64]| -> Vec<f64> {
        lines
            .windows(2)
            .filter_map(|pair| Some((pair.first()? + pair.last()?) / 2.0))
            .collect()
    };
    let (columns, rows) = (middles(&shape.edges), middles(&shape.rows));
    let ([left, .., right], [top, .., bottom]) = (shape.edges.as_slice(), shape.rows.as_slice())
    else {
        return Vec::new();
    };
    // Each fill as a block of slots, by a difference at its corners: a fill
    // costs two searches however much of the grid it lies under.
    let width = columns.len() + 1;
    let mut covered = vec![0i64; width * (rows.len() + 1)];
    let mut add = |row: usize, column: usize, by: i64| {
        if let Some(slot) = covered.get_mut(row * width + column) {
            *slot += by;
        }
    };
    for fill in fills.iter().filter(|fill| fill.inked) {
        let (x0, y0, x1, y1) = fill.rect;
        if x1 < *left || x0 > *right || y1 < *bottom || y0 > *top {
            continue;
        }
        let (c0, c1) = (
            columns.partition_point(|x| *x < x0),
            columns.partition_point(|x| *x <= x1),
        );
        // The rows' middles descend.
        let (r0, r1) = (
            rows.partition_point(|y| *y > y1),
            rows.partition_point(|y| *y >= y0),
        );
        if c0 < c1 && r0 < r1 {
            add(r0, c0, 1);
            add(r0, c1, -1);
            add(r1, c0, -1);
            add(r1, c1, 1);
        }
    }
    let mut above = vec![0i64; width];
    let mut shaded = Vec::with_capacity(rows.len());
    for row in covered.chunks_exact(width).take(rows.len()) {
        let mut across = 0i64;
        for (slot, above) in row.iter().zip(above.iter_mut()) {
            across += slot;
            *above += across;
        }
        shaded.push(above.iter().take(columns.len()).all(|fills| *fills > 0));
    }
    shaded
}

#[cfg(test)]
mod tests {
    use super::{folded, label, shaded, striped, Numbers, Said, Shape};
    use crate::observe::Fill;
    use crate::tables::{rect, HeaderEvidence, InferredCell, InferredTable, TableEvidence};

    /// A page number is a page number whatever its length, alone or in a line.
    #[test]
    fn digits_are_folded_a_run_at_a_time() {
        assert_eq!(folded("Page 9 of 12"), folded("Page 10 of 12"));
        assert_eq!(folded("- 99 -"), folded("100"));
        assert_eq!(folded("iv"), folded("v"));
        assert_ne!(folded("Rates 9"), folded("Prices 9"));
    }

    /// A line goes on with another when it begins with the whole of it at the
    /// end of a word, whichever of several it is.
    #[test]
    fn a_line_goes_on_with_one_it_begins_with_the_whole_of() {
        let begins = |lines: &[&str], text: &str| {
            let mut said = Said::default();
            for line in lines {
                said.add(line);
            }
            said.begins(text)
        };
        let lines = ["Table 3", "Table 3a", "Table", "Zinc", "Tab"];
        for text in ["Table 3", "Table 3 (continued)", "Table 3a, cont.", "Tab."] {
            assert!(begins(&lines, text), "{text}");
        }
        for text in ["Tables", "Ta", "Zin", "", "Zincs", "A table"] {
            assert!(!begins(&lines, text), "{text}");
        }
        // "Table 31" goes on with "Table", a word of its own.
        assert!(begins(&lines, "Table 31"));
        for text in [
            "Table 31",
            "Table 3.1",
            "Table 3-1. Goods",
            "Table 3\u{2013}1",
        ] {
            assert!(!begins(&["Table 3"], text), "{text}");
        }
        for text in ["Table 3. Goods", "Table 3 - Goods", "Table 3, 1 of 2"] {
            assert!(begins(&["Table 3"], text), "{text}");
        }
        // No line, or none with a letter, is gone on with by any.
        assert!(!begins(&[], "Table 3"));
        assert!(!begins(&["", "12", "---"], "12"));
        assert!(!begins(&["", "12", "---"], ""));
    }

    /// A table of `rows`, each cell its text and how many rows and columns it
    /// spans, in the first column free.
    fn table(rows: &[&[(&str, usize, usize)]]) -> InferredTable {
        let mut taken: Vec<Vec<bool>> = vec![vec![false; 8]; rows.len()];
        let mut cells = Vec::new();
        for (row, of) in rows.iter().enumerate() {
            for (text, row_span, col_span) in *of {
                let column = taken[row].iter().position(|t| !t).expect("a column free");
                for down in taken.iter_mut().skip(row).take(*row_span) {
                    down[column..column + col_span].fill(true);
                }
                cells.push(InferredCell {
                    row,
                    column,
                    row_span: *row_span,
                    col_span: *col_span,
                    text: (*text).to_owned(),
                    chars: Vec::new(),
                    line_starts: Vec::new(),
                    tables: Vec::new(),
                    quad: rect(0.0, 0.0, 1.0, 1.0),
                });
            }
        }
        InferredTable {
            rows: rows.len(),
            columns: 8,
            cells,
            right_to_left: false,
            bounds: rect(0.0, 0.0, 1.0, 1.0),
            evidence: TableEvidence::Ruled,
            header: HeaderEvidence::FirstRow,
            permutation: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// The rows a table repeats of another are its first, cell for cell, down
    /// to one no span crosses out of, each with a letter in it or set apart by
    /// the ink.
    #[test]
    fn a_header_is_repeated_cell_for_cell() {
        type Rows<'a> = &'a [&'a [(&'a str, usize, usize)]];
        let repeated = |a: Rows, b: Rows, apart: bool| {
            let mut numbers = Numbers::default();
            let (a, b) = (table(a), table(b));
            let b = numbers.first_rows(&b, b.rows);
            numbers.first_rows(&a, b.rows).repeated_in(&b, apart)
        };
        let head: &[(&str, usize, usize)] = &[("Item", 1, 1), ("Price", 1, 1)];
        let spaced: &[(&str, usize, usize)] = &[("It em ", 1, 1), ("Price", 1, 1)];
        let apple: &[(&str, usize, usize)] = &[("Apple", 1, 1), ("3", 1, 1)];
        let pear: &[(&str, usize, usize)] = &[("Pear", 1, 1), ("4", 1, 1)];
        let zeros: &[(&str, usize, usize)] = &[("0", 1, 1), ("0", 1, 1)];
        for apart in [false, true] {
            assert_eq!(repeated(&[head, apple], &[spaced, pear], apart), 1);
            assert_eq!(
                repeated(&[head, apple, apple], &[head, apple, pear], apart),
                2
            );
            assert_eq!(repeated(&[head, apple], &[head, apple], apart), 2);
            assert_eq!(repeated(&[head], &[head, pear], apart), 1);
            assert_eq!(repeated(&[apple, pear], &[pear, apple], apart), 0);
            // A letter is wanted of each row but a first one set apart.
            assert_eq!(repeated(&[head, zeros], &[head, zeros, pear], apart), 1);
        }
        assert_eq!(repeated(&[zeros, apple], &[zeros, pear], false), 0);
        assert_eq!(repeated(&[zeros, apple], &[zeros, pear], true), 1);

        // A header of two rows, a cell of it spanning both, is repeated whole
        // or not at all.
        let over: &[(&str, usize, usize)] = &[("Item", 2, 1), ("Price", 1, 2)];
        let under: &[(&str, usize, usize)] = &[("net", 1, 1), ("gross", 1, 1)];
        let other: &[(&str, usize, usize)] = &[("low", 1, 1), ("high", 1, 1)];
        let row: &[(&str, usize, usize)] = &[("Fig", 1, 1), ("1", 1, 1), ("2", 1, 1)];
        let more: &[(&str, usize, usize)] = &[("Date", 1, 1), ("3", 1, 1), ("4", 1, 1)];
        assert_eq!(
            repeated(&[over, under, row], &[over, under, more], false),
            2
        );
        assert_eq!(
            repeated(&[over, under, row], &[over, other, more], false),
            0
        );
        // Its digits alone in the second row are no second header row, but the
        // span makes one of the two.
        let years: &[(&str, usize, usize)] = &[("2023", 1, 1), ("2024", 1, 1)];
        assert_eq!(
            repeated(&[over, years, row], &[over, years, more], false),
            2
        );
        // Another span is another cell.
        let wide: &[(&str, usize, usize)] = &[("Item", 1, 2)];
        let narrow: &[(&str, usize, usize)] = &[("Item", 1, 1)];
        assert_eq!(repeated(&[wide, row], &[narrow, more], false), 0);
    }

    /// A line's label is its words up to its first number, and no more.
    #[test]
    fn a_label_ends_with_the_first_number() {
        assert_eq!(label("Table 3. Goods by weight"), Some("Table 3"));
        assert_eq!(label("Tabelle A.3.1: Waren 2"), Some("Tabelle A.3.1"));
        assert_eq!(label("\u{8868}3 \u{5546}\u{54c1}"), Some("\u{8868}3"));
        assert_eq!(label("Goods by weight"), None);
        assert_eq!(label(""), None);
    }

    /// Rows shaded in turn are a stripe; a shaded header, or one with a shaded
    /// total, is not, nor is a row shaded but for one slot.
    #[test]
    fn a_stripe_is_shading_that_changes_down_the_rows() {
        let shape = |rows: usize| Shape {
            edges: vec![0.0, 10.0, 20.0],
            rows: (0..=rows).map(|row| 100.0 - row as f64 * 10.0).collect(),
        };
        let fill = |row: usize, x0: f64, x1: f64| {
            let top = 100.0 - row as f64 * 10.0;
            Fill {
                rect: (x0, top - 10.0, x1, top),
                inked: true,
            }
        };
        let rows = |shaded: &[usize]| -> Vec<Fill> {
            shaded.iter().map(|row| fill(*row, 0.0, 20.0)).collect()
        };
        let striped = |shape: &Shape, fills: &[Fill]| striped(&shaded(shape, fills));
        assert!(striped(&shape(6), &rows(&[0, 2, 4])));
        assert!(striped(&shape(6), &rows(&[1, 3, 5])));
        assert!(!striped(&shape(6), &rows(&[0])));
        assert!(!striped(&shape(6), &rows(&[0, 5])));
        assert!(!striped(&shape(2), &rows(&[0])));
        // Half of each row, and then the other half of it too.
        let mut halves: Vec<Fill> = [2, 4].iter().map(|row| fill(*row, 0.0, 10.0)).collect();
        assert!(!striped(&shape(6), &halves));
        halves.extend([2, 4].iter().map(|row| fill(*row, 10.0, 20.0)));
        assert!(striped(&shape(6), &halves));
        // White is no shade.
        let white = |mut fill: Fill| {
            fill.inked = false;
            fill
        };
        let white: Vec<Fill> = rows(&[0, 2, 4]).into_iter().map(white).collect();
        assert!(!striped(&shape(6), &white));
    }
}
