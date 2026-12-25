//! The borders of a table whose borders are one, CSS 2.2 §17.6.2.
//!
//! Each side of a cell is at a line of the grid, and every box that meets there brings the
//! border that it states to it: the cells on both sides, their rows and row groups, the
//! columns, the column groups and the table. [`table::collapse`] applies §17.6.2.1's five
//! rules to them, and what wins is the cells' to draw. No other box draws any: the table's
//! own has none, and no padding, wherever it has a cell to draw them
//! ([`Builder::style_of`]).
//!
//! **Half the width that wins at an inner line, and the whole of it at an outer one.**
//! §17.6.2 centres a border on its line, which has half of an outermost one outside the
//! table's box. Here that half is inside: the ink is the same, and nothing of a table is
//! in its margin.
//!
//! **A row with nothing in it has no height, so the lines over it and under it are one**,
//! where all that is stated at either meets. At the table's first line and at its last one
//! the table's own border does too, however many such rows are before or after the cells.
//!
//! [`Builder::style_of`]: super::Builder::style_of

use std::ops::Range;

use tinker_pdf_css::property::{BorderStyle, Color, LengthPercentage, Side, Sides, Size};

use super::Collapsed;
use crate::table::{self, ColumnBox, Edge, Grid, Origin, Slot, TableBox};
use crate::BoxNode;

/// A table's grid, for what meets at its lines.
pub(super) struct Lines<'t> {
    pub table: &'t BoxNode,
    pub tree: &'t TableBox<'t>,
    pub grid: &'t Grid,
    /// Which of [`Grid::slots`] is in each row and column.
    pub occupancy: &'t [Vec<Option<usize>>],
    /// Every row, in the order they are drawn in.
    pub rows_of: &'t [(usize, usize)],
    /// [`solid_rows`].
    pub solid: &'t [bool],
}

/// Which of a table's rows have something in them: a cell, be it one that is over them as
/// well, or a height of their own.
pub(super) fn solid_rows(
    tree: &TableBox<'_>,
    grid: &Grid,
    rows_of: &[(usize, usize)],
) -> Vec<bool> {
    let is_high = |&(group, row): &(usize, usize)| {
        let height = tree.groups[group].rows[row]
            .node
            .map(|row| row.style.height);
        matches!(height, Some(Size::Length(LengthPercentage::Px(px))) if px > 0.0)
    };
    let mut solid: Vec<bool> = rows_of.iter().map(is_high).collect();
    for slot in &grid.slots {
        for row in solid.iter_mut().skip(slot.top).take(slot.rows) {
            *row = true;
        }
    }
    solid
}

/// The border that a box states on one side.
///
/// Stated and not used: §8.5.3 makes the used width of a `hidden` border zero, and
/// §17.6.2.1's first rule has such a border win over every other. A build that went by the
/// used ones would find it at zero, have it lose, and draw the border the author hid.
fn stated(node: &BoxNode, side: Side, origin: Origin) -> Edge {
    Edge {
        style: node.style.border_style.get(side),
        width: node.style.border_width.get(side).max(0.0),
        color: node.style.border_color.get(side),
        origin,
    }
}

impl Lines<'_> {
    /// The borders of the cells in `slots`. With `again`, those of a footer where another
    /// page has it: the footer's first row, and the row that is over it there.
    pub fn around(&self, slots: Range<usize>, again: Option<(usize, usize)>) -> Vec<Collapsed> {
        let slots = self.grid.slots.get(slots).unwrap_or_default();
        slots.iter().map(|slot| self.of(slot, again)).collect()
    }

    fn of(&self, slot: &Slot, again: Option<(usize, usize)>) -> Collapsed {
        let me = self.cell(slot);
        let rows = slot.top..slot.top + slot.rows;
        let columns = slot.left..slot.left + slot.columns;

        // The rows with something in them next to it, and those with nothing before them.
        let mut over = self.solid[..rows.start].iter().rposition(|solid| *solid);
        let mut to_over = over.map_or(0, |over| over + 1)..rows.start;
        if let Some((footer, row)) = again.filter(|again| over.is_none_or(|over| over < again.0)) {
            (over, to_over) = (Some(row), footer..rows.start);
        }
        let under = self.solid[rows.end..].iter().position(|solid| *solid);
        let under = under.map(|under| rows.end + under);
        let to_under = rows.end..under.unwrap_or(self.grid.rows);
        let left = columns.start.checked_sub(1);
        let right = Some(columns.end).filter(|right| *right < self.grid.columns);

        // What is at each line, from the top down and from the left on: of two borders that
        // are alike in everything, the first is the one that is drawn (§17.6.2.1).
        let mut top = Vec::new();
        if let Some(over) = over {
            top.extend(self.cells(over..over + 1, columns.clone(), Side::Bottom));
        }
        top.push(stated(me, Side::Top, Origin::Cell));
        self.between_rows((over, to_over, Some(rows.start)), &columns, &mut top);

        let mut bottom = vec![stated(me, Side::Bottom, Origin::Cell)];
        if let Some(under) = under {
            bottom.extend(self.cells(under..under + 1, columns.clone(), Side::Top));
        }
        self.between_rows((Some(rows.end - 1), to_under, under), &columns, &mut bottom);

        let mut before = Vec::new();
        if let Some(left) = left {
            before.extend(self.cells(rows.clone(), left..left + 1, Side::Right));
        }
        before.push(stated(me, Side::Left, Origin::Cell));
        self.between_columns((left, Some(columns.start)), &rows, &mut before);

        let mut after = vec![stated(me, Side::Right, Origin::Cell)];
        if let Some(right) = right {
            after.extend(self.cells(rows.clone(), right..right + 1, Side::Left));
        }
        self.between_columns((Some(columns.end - 1), right), &rows, &mut after);

        let mut border = Collapsed {
            width: Sides::all(0.0),
            style: Sides::all(BorderStyle::None),
            color: Sides::all(Color::BLACK),
        };
        for (side, edges, is_outer) in [
            (Side::Top, top, over.is_none()),
            (Side::Right, after, right.is_none()),
            (Side::Bottom, bottom, under.is_none()),
            (Side::Left, before, left.is_none()),
        ] {
            let won = table::collapse(&edges);
            let used = won.used_width();
            border
                .width
                .set(side, if is_outer { used } else { used / 2.0 });
            border.style.set(side, won.style);
            border.color.set(side, won.color);
        }
        border
    }

    fn cell(&self, slot: &Slot) -> &BoxNode {
        let row = &self.tree.groups[slot.group].rows[slot.row];
        row.cells[slot.cell].content.node()
    }

    /// What the cells in `rows` and `columns` state on one side.
    fn cells(
        &self,
        rows: Range<usize>,
        columns: Range<usize>,
        side: Side,
    ) -> impl Iterator<Item = Edge> + '_ {
        let rows = self.occupancy.get(rows).unwrap_or_default().iter();
        let slots = rows.flat_map(move |row| row.get(columns.clone()).unwrap_or_default());
        let slots = slots.flatten().filter_map(|at| self.grid.slots.get(*at));
        slots.map(move |slot| stated(self.cell(slot), side, Origin::Cell))
    }

    /// What is not a cell's at the line under the row `over` and over the row `under`, over
    /// `columns`. The rows between the two have nothing in them. With no row on one side it
    /// is the table's first line, or its last.
    fn between_rows(
        &self,
        (over, between, under): (Option<usize>, Range<usize>, Option<usize>),
        columns: &Range<usize>,
        edges: &mut Vec<Edge>,
    ) {
        let group = |group: usize, side: Side| {
            let node = self.tree.groups[group].node;
            node.map(|node| stated(node, side, Origin::RowGroup))
        };
        // The group that the row over the next one is in.
        let mut last = None;
        for at in over.into_iter().chain(between).chain(under) {
            let (in_group, row) = self.rows_of[at];
            let row = self.tree.groups[in_group].rows[row].node;
            let begins = last != Some(in_group);
            if begins {
                edges.extend(last.and_then(|last| group(last, Side::Bottom)));
            }
            if Some(at) != over {
                if begins {
                    edges.extend(group(in_group, Side::Top));
                }
                edges.extend(row.map(|row| stated(row, Side::Top, Origin::Row)));
            }
            if Some(at) != under {
                edges.extend(row.map(|row| stated(row, Side::Bottom, Origin::Row)));
            }
            last = Some(in_group);
        }
        if under.is_none() {
            edges.extend(last.and_then(|last| group(last, Side::Bottom)));
        }
        let sides = [(Side::Top, over), (Side::Bottom, under)];
        for (side, _) in sides.into_iter().filter(|(_, row)| row.is_none()) {
            edges.push(stated(self.table, side, Origin::Table));
            for column in columns.clone().filter_map(|at| self.tree.columns.get(at)) {
                let (own, group) = (column.node, column.group);
                edges.extend(own.map(|own| stated(own, side, Origin::Column)));
                edges.extend(group.map(|group| stated(group, side, Origin::ColumnGroup)));
            }
        }
    }

    /// What is not a cell's at the line between the column `left` and the column `right`,
    /// beside `rows`. With no column on one side it is the table's first line, or its last.
    fn between_columns(
        &self,
        (left, right): (Option<usize>, Option<usize>),
        rows: &Range<usize>,
        edges: &mut Vec<Edge>,
    ) {
        let column = |at: Option<usize>| at.and_then(|at| self.tree.columns.get(at));
        let sides = [(column(left), Side::Right), (column(right), Side::Left)];
        for (column, side) in &sides {
            let own = column.and_then(|column| column.node);
            edges.extend(own.map(|own| stated(own, *side, Origin::Column)));
        }
        // Two columns of one group have none of its borders between them.
        let group = |column: Option<&ColumnBox<'_>>| {
            let group = column.and_then(|column| column.group);
            group.map(std::ptr::from_ref)
        };
        if group(sides[0].0) != group(sides[1].0) {
            for (column, side) in &sides {
                let own = column.and_then(|column| column.group);
                edges.extend(own.map(|own| stated(own, *side, Origin::ColumnGroup)));
            }
        }
        let side = match (left, right) {
            (Some(_), Some(_)) => return,
            (None, _) => Side::Left,
            (_, None) => Side::Right,
        };
        edges.push(stated(self.table, side, Origin::Table));
        for &(group, row) in self.rows_of.get(rows.clone()).unwrap_or_default() {
            let group = &self.tree.groups[group];
            let row = group.rows[row].node;
            edges.extend(row.map(|row| stated(row, side, Origin::Row)));
            let group = group.node;
            edges.extend(group.map(|group| stated(group, side, Origin::RowGroup)));
        }
    }
}
