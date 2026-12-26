//! A table laid out a part at a time ([`crate::part`]), as the flow builds it.
//!
//! What a part cannot find in its own tree it takes from the mark that the one before it
//! left, and there is no other difference to a table that is laid out at once: the rows
//! that are kept are set where the mark has them, and the rest follows from there.

use super::{Band, BlockRecord, Builder, Collapsed, Ends, Item, ItemKind, Ruled, SetRows};
use crate::fragment::Reached;
use crate::metrics::Metrics;
use crate::part::{Mark, Next, NotInParts, Part};
use crate::table::{Grid, GroupKind, Slot, TableBox};
use crate::{BoxNode, Content, Refusal, Warning};

/// The table that is laid out in parts, while the flow is built.
pub(super) struct Parts<'a> {
    of: &'a Part<'a>,
    at: At,
    /// The records of the boxes of the column that the table is in, and its own.
    holders: Vec<usize>,
    /// [`Mark::under`].
    under: Option<f64>,
    /// The first of those boxes to end whose height is less than its rows have made its
    /// content.
    past: Option<Lower>,
}

/// A box round the table that has ended and is lower than its content, and how much there
/// was of the flow then.
#[derive(Clone, Copy)]
struct Lower {
    block: usize,
    items: usize,
    floats: usize,
    placings: usize,
}

/// Where the layout is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// At what each part has: what is before the table, its captions and its header.
    Before,
    /// In a cell of the body or of the footer, which was begun when there were `within`
    /// containing blocks.
    Rows { within: usize },
    /// Past the table.
    After,
}

/// The table's rows in the column, for [`crate::fragment`].
#[derive(Clone, Debug)]
pub(crate) struct Rows {
    /// The first item of the body's rows, the spacing over the first of them.
    pub body: usize,
    /// The bands that they are in, of which each has two items: that over it, and its own.
    pub bands: Vec<Band>,
    /// How many of the column's items are what they are whatever comes after the rows.
    pub certain: usize,
    /// The last number in the reading order before the footer, and its first item.
    pub footer: (usize, usize),
    /// The same of what is after the table, whose last band the item is, and how many
    /// floats of the column were before that.
    pub after: (usize, usize),
    pub floats: usize,
    /// [`Mark::columns`].
    pub columns: Vec<f64>,
    /// [`Mark::borders`].
    pub borders: [Vec<Collapsed>; 2],
    /// [`Mark::under`].
    pub under: Option<f64>,
}

impl Rows {
    /// Which item of the column the box of this number in the reading order is in, or
    /// comes after.
    pub fn item_of(&self, stamp: usize) -> usize {
        if stamp > self.after.0 {
            return self.after.1;
        }
        if stamp > self.footer.0 {
            return self.footer.1;
        }
        self.band_of(stamp)
            .map_or(0, |band| self.body + 2 * band + 1)
    }

    /// Which band of the body's rows that box is in, if it is in one.
    pub fn band_of(&self, stamp: usize) -> Option<usize> {
        if stamp > self.footer.0 {
            return None;
        }
        self.bands
            .partition_point(|band| band.order < stamp)
            .checked_sub(1)
    }
}

/// What was met in the cells of one row.
#[derive(Clone, Debug, Default)]
pub(super) struct Seen {
    /// The last number in the reading order before them.
    pub order: usize,
    pub warnings: Vec<(Warning, usize)>,
}

impl<'a> Parts<'a> {
    pub fn new(of: &'a Part<'a>) -> Parts<'a> {
        Parts {
            of,
            at: At::Before,
            holders: Vec::new(),
            under: of.from.and_then(|mark| mark.under),
            past: None,
        }
    }
}

impl<'a, M: Metrics> Builder<'a, M> {
    /// Whether `node` is the table that is laid out in parts, where the flow is the
    /// page's own column.
    pub(super) fn is_in_parts(&self, node: &BoxNode) -> bool {
        let is_it = |part: &Parts<'_>| node.anchor == Some(part.of.table);
        self.aside == 0 && self.part.as_deref().is_some_and(is_it)
    }

    /// What the part before this one left of the table.
    pub(super) fn mark(&self) -> Option<&'a Mark> {
        self.part.as_deref().and_then(|part| part.of.from)
    }

    /// Whether the record `block` of the flow is of a box that the table is in, or its
    /// own.
    pub(super) fn holds_rows(&self, block: usize) -> bool {
        let holds = |part: &Parts<'_>| part.holders.contains(&block);
        self.aside == 0 && self.part.as_deref().is_some_and(holds)
    }

    /// How high the rows are that are done and that the box with the record `block` begins
    /// with: they are not in the flow, whose first row is where the column has it.
    pub(super) fn over_rows(&self, block: usize) -> f64 {
        let first = self.flow.blocks.get(block).and_then(|record| record.first);
        let first = first.and_then(|first| self.flow.items.get(first));
        let band = self.mark().and_then(|mark| mark.bands.first());
        match (first, band) {
            (Some(first), Some(band)) if self.holds_rows(block) && first.y >= band.y => band.top,
            _ => 0.0,
        }
    }

    /// Notes that the rows go on past the height of the box with the record `block`, which
    /// the table is in and which ends here.
    ///
    /// The pages that the rows go on over are the same whether the box is as high as it says
    /// or as they are, so it is as high as they are; and what turns on its edge would be on
    /// pages that are done ([`Builder::end_past`]).
    pub(super) fn note_past(&mut self, block: usize) {
        let ended = Lower {
            block,
            items: self.flow.items.len(),
            floats: self.flow.floats.len(),
            placings: self.placings.len(),
        };
        if let Some(part) = self.part.as_deref_mut() {
            part.past.get_or_insert(ended);
        }
    }

    /// Refuses the table where a box round it is lower than its rows and something shows
    /// that: what is after the box, or a box that is drawn and ends with it.
    pub(super) fn end_past(&mut self) {
        let Some((part, past)) = self
            .part
            .as_deref()
            .and_then(|part| Some((part, part.past?)))
        else {
            return;
        };
        let round = part.holders.iter().filter(|holder| **holder <= past.block);
        let mut round = round.filter_map(|holder| self.flow.blocks.get(*holder));
        let is_drawn = round.any(|record| record.painted || record.clip.any());
        let after = self.flow.items.get(past.items..).unwrap_or_default();
        let is_text = |item: &Item| {
            matches!(
                item.kind,
                ItemKind::Line(_)
                    | ItemKind::Rows(_)
                    | ItemKind::FlexLine(_)
                    | ItemKind::Columns(_)
                    | ItemKind::Beyond(_)
            )
        };
        let is_seen = |record: &BlockRecord| {
            let is_after = record.first.is_some_and(|first| first >= past.items);
            is_after && (record.painted || record.replaced.is_some())
        };
        let goes_on = after.iter().any(is_text)
            || self.flow.blocks.iter().any(is_seen)
            || self.flow.floats.len() > past.floats
            || self.placings.len() > past.placings;
        if is_drawn || goes_on {
            let anchor = self.flow.blocks[past.block].anchor;
            self.refuse_parts(NotInParts::Height(anchor));
        }
    }

    /// Has the table be refused at the next box, or at the end of the flow.
    pub(super) fn refuse_parts(&mut self, why: NotInParts) {
        self.deferred.get_or_insert(Refusal::NotInParts(why));
    }

    /// Where the floats end that the table is under, in each part after the one that found
    /// it: the rows of those are others.
    pub(super) fn under(&self, node: &BoxNode) -> Option<Option<f64>> {
        let is_known = self.is_in_parts(node) && self.mark().is_some();
        self.part
            .as_deref()
            .filter(|_| is_known)
            .map(|part| part.under)
    }

    /// Notes what [`Builder::under`] says from the next part on. The numbers in the
    /// reading order that a trial of the table took are given back, down to `resume`: no
    /// part after this one has a trial, and each has the same numbers over the rows.
    pub(super) fn note_under(&mut self, node: &BoxNode, bottom: Option<f64>, resume: usize) {
        if self.is_in_parts(node) {
            self.sequence = resume;
            if let Some(part) = self.part.as_deref_mut() {
                part.under = bottom;
            }
        }
    }

    /// Begins the table, whose groups have to be as [`Part`] says.
    pub(super) fn begin_parts(
        &mut self,
        tree: &TableBox<'_>,
        rows_of: &[(usize, usize)],
    ) -> Result<(), Refusal> {
        let holders = self.open.clone();
        let is_clipped = !self.clipped.is_empty();
        let Some(part) = self.part.as_deref_mut() else {
            return Ok(());
        };
        part.holders = holders;
        if is_clipped {
            return Err(Refusal::NotInParts(NotInParts::Clipped));
        }
        if tree
            .visual_groups()
            .into_iter()
            .enumerate()
            .any(|(at, group)| at != group)
        {
            return Err(Refusal::NotInParts(NotInParts::Table));
        }
        for &row in rows_of {
            let group = &tree.groups[row.0];
            // One that a style sheet has in a group is by the name of that.
            let own = group.node.and_then(|group| group.anchor);
            let anchor = anchor_of(tree, row);
            let is_given = anchor
                .filter(|anchor| Some(*anchor) != own)
                .is_some_and(|anchor| part.of.rows.contains(&anchor));
            if is_given != (group.kind == GroupKind::Body) {
                let about = anchor.or_else(|| anchor_in(tree, row));
                return Err(Refusal::NotInParts(NotInParts::Row(about)));
            }
        }
        Ok(())
    }

    /// Whether the table has been met, which it is not where it is in a flow of its own.
    pub(super) fn has_met_parts(&self) -> bool {
        self.part.as_deref().is_none_or(|part| part.at == At::After)
    }

    /// Has the grid be as many columns wide as the header, the footer and the first row
    /// with a cell make it, which is what the pages are that are done.
    pub(super) fn hold_columns(
        &self,
        tree: &TableBox<'_>,
        rows_of: &[(usize, usize)],
        grid: &mut Grid,
    ) -> Result<(), Refusal> {
        let is_body = |slot: &&Slot| tree.groups[slot.group].kind == GroupKind::Body;
        let reach = |slot: &Slot| slot.left + slot.columns;
        let columns = match self.mark() {
            Some(mark) => mark.columns.len(),
            None => {
                let first = grid.slots.iter().find(is_body).map(|slot| slot.top);
                let counts = |slot: &&Slot| !is_body(slot) || Some(slot.top) == first;
                let known = grid.slots.iter().filter(counts);
                known.map(reach).max().unwrap_or(0)
            }
        };
        if let Some(past) = grid.slots.iter().find(|slot| reach(slot) > columns) {
            let row = rows_of.get(past.top).and_then(|row| anchor_of(tree, *row));
            return Err(Refusal::NotInParts(NotInParts::Columns { row, columns }));
        }
        grid.columns = columns;
        Ok(())
    }

    /// Notes that the cells of a `row` of the table come next, where it is one of those
    /// from `first` on. The first of the body's that a part has is where the mark has it in
    /// the reading order.
    pub(super) fn begin_row(&mut self, table: &Ruled<'_>, first: usize, row: usize) -> Seen {
        let within = self.positioned.len();
        let kind = table
            .rows_of
            .get(row)
            .map(|row| table.tree.groups[row.0].kind);
        let order = self.mark().and_then(|mark| Some(mark.bands.first()?.order));
        if let Some(part) = self.part.as_deref_mut().filter(|_| row >= first) {
            let was = part.at;
            part.at = match kind {
                Some(GroupKind::Header) => At::Before,
                _ => At::Rows { within },
            };
            if was == At::Before && kind == Some(GroupKind::Body) {
                self.sequence = order.unwrap_or(self.sequence);
            }
        }
        Seen {
            order: self.sequence,
            warnings: Vec::new(),
        }
    }

    /// Notes that the table's cells are all laid out.
    pub(super) fn end_parts(&mut self) {
        if let Some(part) = self.part.as_deref_mut() {
            part.at = At::After;
        }
    }

    /// Whether a box may be out of the flow here whose containing block is the one at `at`
    /// of those that are open: each page that it can be on has to be one that is not done.
    pub(super) fn may_be_positioned(
        &self,
        node: &BoxNode,
        is_fixed: bool,
        at: usize,
    ) -> Result<(), Refusal> {
        let is_refused = match self.part.as_deref().map(|part| part.at) {
            None | Some(At::Before) => false,
            Some(At::Rows { within }) => is_fixed || at < within,
            Some(At::After) => is_fixed,
        };
        match is_refused {
            true => Err(Refusal::NotInParts(NotInParts::Positioned(node.anchor))),
            false => Ok(()),
        }
    }

    /// How many of the bands of the body's rows are what they are whatever rows come after
    /// them.
    ///
    /// The last row is the last child of its group as far as a stylesheet can see, until
    /// another is given, and what a cell spans goes on into rows that are not there yet. A
    /// collapsed border is that of the rows on both sides of it, so there the band over
    /// one that is not certain is not certain either, nor is any that has only bands with
    /// nothing in them between it and that ([`Ruled::solid`]).
    fn certain_bands(
        &self,
        table: &Ruled<'_>,
        bands: &[(usize, usize)],
        collapsing: bool,
    ) -> usize {
        let Some(last) = bands.len().checked_sub(1) else {
            return 0;
        };
        let open = table.rows_of.get(bands[last].0).map(|row| row.0);
        let goes_on = |slot: &&Slot| {
            let rows = span_of(table.tree, slot);
            Some(slot.group) == open && (rows == 0 || rows > slot.rows)
        };
        let slots = table.grid.slots.iter();
        let unfinished = slots.clone().find(goes_on).map(|slot| slot.top);
        let unfinished = unfinished.map_or(last, |row| {
            bands.partition_point(|band| band.1 <= row).min(last)
        });
        match collapsing {
            true => {
                let mut over = bands.iter().take(unfinished);
                over.rposition(|band| table.is_solid(*band)).unwrap_or(0)
            }
            false => unfinished,
        }
    }

    /// Has the page cutter know of the table's rows, once they are items: of the table's
    /// `bands` those of the body are at `ys`, the first with the item `body`; its rows are
    /// `set`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn note_rows(
        &mut self,
        table: &Ruled<'_>,
        ends: &Ends,
        (bands, ys): (&[(usize, usize)], &[f64]),
        body: usize,
        set: &SetRows,
        collapsing: bool,
        borders: [Vec<Collapsed>; 2],
    ) {
        let Ruled {
            tree,
            grid,
            rows_of,
            ..
        } = *table;
        let header = bands.partition_point(|band| band.0 < ends.header);
        let footer = bands.partition_point(|band| band.0 < ends.footer);
        let rows = &bands[header..footer];
        let certain = match self.certain_bands(table, rows, collapsing) {
            // The borders of the header, and what is said of a page break over the table,
            // are of the first row.
            0 => 0,
            certain => body + 2 * certain,
        };
        let certain = match self.part.as_deref().is_some_and(|part| part.of.goes_on) {
            true => certain,
            false => usize::MAX,
        };
        let order_of = |row: usize| set.seen.get(row).map(|seen| seen.order);
        let last = self.sequence;
        let mut kept = Vec::with_capacity(rows.len());
        for (&(from, to), y) in rows.iter().zip(ys) {
            let mut warnings: Vec<(Warning, usize)> = Vec::new();
            for said in set.seen.get(from..to).unwrap_or_default() {
                tell(&mut warnings, &said.warnings);
            }
            let slots = grid.slots.get(grid.slots_of(from..to)).unwrap_or_default();
            kept.push(Band {
                row: anchor_of(tree, rows_of[from]).unwrap_or_default(),
                y: *y,
                top: set.tops[from],
                order: order_of(from).unwrap_or(last),
                solid: table.is_solid((from, to)),
                clamped: slots.iter().any(|slot| span_of(tree, slot) > slot.rows),
                warnings,
            });
        }
        let under = self.part.as_deref().and_then(|part| part.under);
        self.flow.rows = Some(Box::new(Rows {
            body,
            bands: kept,
            certain,
            footer: (
                order_of(ends.footer).unwrap_or(last),
                body + 2 * rows.len() + 1,
            ),
            after: (last, self.flow.items.len().saturating_sub(2)),
            floats: self.flow.floats.len(),
            columns: table.columns.to_vec(),
            borders,
            under,
        }));
        if let Some(Next::Rows(item, drawn)) = self.mark().map(|mark| mark.next) {
            self.reached = self
                .reached
                .is_some()
                .then(|| Reached::at((body + item, drawn)));
        }
    }
}

/// The anchor of a row of a table, `(group, row)`.
fn anchor_of(tree: &TableBox<'_>, (group, row): (usize, usize)) -> Option<u32> {
    tree.groups[group].rows[row].node.and_then(|row| row.anchor)
}

/// The anchor of the first box with one in a row that is generated: of a cell, or of what
/// is in one that is generated too (CSS 2.2 §17.2.1).
fn anchor_in(tree: &TableBox<'_>, (group, row): (usize, usize)) -> Option<u32> {
    let cells = tree.groups[group].rows[row].cells.iter();
    let mut cells = cells.map(|cell| cell.content.node());
    cells.find_map(|cell| {
        let inside = match &cell.content {
            Content::Children(inside) => inside.as_slice(),
            _ => &[],
        };
        let inside = inside.iter().find_map(|node| node.anchor);
        cell.anchor.or(inside)
    })
}

/// How many rows the cell in a slot asks to span, none being all that are left of its
/// group.
fn span_of(tree: &TableBox<'_>, slot: &Slot) -> usize {
    let cell = &tree.groups[slot.group].rows[slot.row].cells[slot.cell];
    cell.span.rows as usize
}

/// Adds what is `said` to `warnings`.
pub(crate) fn tell(warnings: &mut Vec<(Warning, usize)>, said: &[(Warning, usize)]) {
    for (warning, count) in said {
        match warnings.iter_mut().find(|(one, _)| one == warning) {
            Some((_, all)) => *all += count,
            None => warnings.push((warning.clone(), *count)),
        }
    }
}
