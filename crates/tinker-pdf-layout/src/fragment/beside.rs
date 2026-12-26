//! The flows that go on beside the column and over pages of their own: what a box holds
//! past its height ([`Beyond`]).
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! Each begins on the page that its place in the column is on, as far down that as there,
//! and goes on at the top of the next one for as many as it takes, whatever the column does
//! meanwhile (`css-break-3` §2.1). It is cut by [`span`], as the column is, so there is one
//! cutter and every rule of it is every flow's.
//!
//! **What is painted over what is the document's order and not the flows'** (CSS 2.2
//! Appendix E): the boxes in it go over those that it is in and under those that begin after
//! it, on whatever page they meet, and what floats in it over all of these.

use std::collections::BTreeMap;

use super::{
    begin, beside, draw_boxes, draw_items, emit, permitted, slice, span, tell, warn, Column,
    Cutting, Drawn, FloatCursor, Here, On, Sheet, Slice, Tier, Within, EPSILON,
};
use crate::flow::{Beyond, FloatRecord, Item, ItemKind, Name};
use crate::Warning;

/// A flow beside another, from the page that it begins on to the last that has something of
/// it.
#[derive(Clone, Debug)]
pub(super) struct Going<'a> {
    beyond: &'a Beyond,
    /// Which item it is of the flow that it goes on beside, or which of those has it in it.
    pub at: usize,
    /// Whether that has it in it: a cell of a row, or a box on a line.
    pub is_in: bool,
    /// How far down the column its top is, where it begins.
    place: f64,
    /// Its first item that is not all on a page, and how much of that is.
    next: (usize, f64),
    /// What of it is at the top of the page, and how far it has come; nothing before a page
    /// has some of it.
    column: Option<(f64, Column)>,
    /// What of it is on the page.
    here: Option<Here>,
    /// The box that it is the content of.
    within: Within,
    floats: Vec<Drawn<'a>>,
    /// Those that go on beside it.
    inner: Vec<Going<'a>>,
}

/// How far such a flow had got when the pages of one part of a table ended
/// ([`crate::part::Mark`]).
#[derive(Clone, Debug)]
pub(crate) struct Passed {
    place: f64,
    pub(super) next: (usize, f64),
    column: Option<(f64, Column)>,
    within: Within,
    floats: Vec<FloatCursor>,
}

/// Whether the column may go on where it comes to the place of a flow beside it and there is
/// `room` left on the page, of the `page` that a whole one has: what is first in that has
/// room there, or is cut there because no page would have room for it, or a page may end
/// before it, and then the flow begins on the next one.
pub(super) fn has_room(beyond: &Beyond, room: f64, page: f64) -> bool {
    let Some(first) = beyond.flow.items.first() else {
        return true;
    };
    if first.height <= room + EPSILON {
        return match &first.kind {
            ItemKind::Beyond(inner) => has_room(inner, room, page),
            _ => true,
        };
    }
    match &first.kind {
        ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band)
            if first.height > page + EPSILON && room > EPSILON =>
        {
            !slice((band.as_ref().into(), 0.0), 0.0, room, page).1
        }
        _ => permitted(&beyond.flow, 0, Tier::All).is_some(),
    }
}

impl<'a> Going<'a> {
    fn new(beyond: &'a Beyond, at: usize, place: f64) -> Going<'a> {
        Going {
            beyond,
            at,
            is_in: false,
            place,
            next: (0, 0.0),
            column: None,
            here: None,
            within: Within::default(),
            floats: Drawn::none_of(beyond.flow.floats.len()),
            inner: Vec::new(),
        }
    }

    /// The one that the item at `at` of a flow is, which is `y` down the page that is drawn.
    pub fn begin(beyond: &'a Beyond, at: usize, y: f64, out: &mut Sheet<'a>) -> Going<'a> {
        let mut going = Going::new(beyond, at, out.top + y);
        going.find(y, true, out);
        going
    }

    /// Goes on with it on the next page, from `under` down that.
    pub fn go_on(&mut self, under: f64, out: &mut Sheet<'a>) {
        self.find(under, false, out);
    }

    /// Finds what of it is on the page that is drawn, `from` down that, where it `begins`
    /// or goes on.
    fn find(&mut self, from: f64, begins: bool, out: &mut Sheet<'a>) {
        let flow = &self.beyond.flow;
        self.here = None;
        if let Some(passed) = out.before {
            let passed = passed.get(&self.beyond.name);
            let (at, drawn) = passed.map_or((flow.items.len(), 0.0), |passed| passed.next);
            let cut = Slice {
                from: f64::NEG_INFINITY,
                to: drawn,
            };
            self.show(
                Here {
                    cutting: Cutting {
                        cut: Cutting::first(at, cut),
                        ..Cutting::NONE
                    },
                    ..Here::all(at + usize::from(drawn > 0.0), from)
                },
                out,
            );
            return;
        }
        let Some(first) = flow.items.get(self.next.0) else {
            // What floats in it may be higher than it is, and so may what goes on beside it.
            if let Some((top, column)) = &mut self.column {
                *top += out.height;
                *column = Column::FINISHED;
            }
            for inner in &mut self.inner {
                inner.go_on(from, out);
            }
            return;
        };
        let room = match self.beyond.is_hidden {
            true => f64::INFINITY,
            false => out.height - from,
        };
        let mut said = Vec::new();
        let whole = (room, out.height);
        let span = span(flow, self.next, self.next.0, whole, out.paginate, &mut said);
        // One that begins further down than at the top of a page has a whole one before it,
        // where it has room for what it has none for here.
        let is_cut = first.height > room + EPSILON && first.height <= out.height + EPSILON;
        if begins && from > EPSILON && (is_cut || !span.by_rules) {
            let waiting = Column {
                reach: f64::NEG_INFINITY,
                done: 0,
            };
            let on = On {
                top: out.top,
                from: None,
                column: waiting,
            };
            out.beside.insert(self.beyond.name, on);
            return;
        }
        tell(&mut out.warnings, &said);
        let offset = from - span.origin;
        if let Some((_, rows)) = span.header {
            out.again.push((rows, from));
        }
        if let Some((_, rows)) = span.footer {
            out.again.push((rows, span.ending.bottom + offset));
        }
        if span.is_without_its_rows() {
            warn(&mut out.warnings, Warning::TableHeaderNotRepeated);
        }
        let here = Here {
            start: self.next.0,
            end: span.ending.end,
            offset,
            place: self.place,
            cutting: span.cutting(),
        };
        let column = span.ending.column;
        self.column = Some((-offset, column));
        let on = On {
            top: here.top(),
            from: (!begins).then_some(self.place + first.y + self.next.1),
            column: Column {
                reach: self.place + column.reach,
                done: column.done,
            },
        };
        out.beside.insert(self.beyond.name, on);
        assert!(
            span.ending.next > self.next,
            "a page break made no progress"
        );
        self.next = span.ending.next;
        self.show(here, out);
    }

    /// Has what `here` says of it be on the page, with what goes on beside that.
    fn show(&mut self, here: Here, out: &mut Sheet<'a>) {
        let flow = &self.beyond.flow;
        self.here = Some(here);
        begin(&flow.items, &flow.blocks, here, &mut self.inner, out);
    }

    /// Whether its boxes are drawn with the item that it is in, which the page has as well
    /// if its own items are those from `start` on.
    pub fn is_with_its_item(&self, start: usize) -> bool {
        self.is_in && self.at >= start
    }

    /// Draws the boxes of it that are on the page.
    pub fn draw_boxes(&self, out: &mut Sheet<'a>) {
        let flow = &self.beyond.flow;
        match self.here {
            Some(here) => draw_boxes(&flow.items, &flow.blocks, here, &self.inner, out),
            None => {
                for inner in &self.inner {
                    inner.draw_boxes(out);
                }
            }
        }
    }

    /// Draws the rest of what is on the page. It is in the box that `within` is of, which is
    /// known on the page that it begins on.
    pub fn draw_items(&mut self, within: Option<Within>, out: &mut Sheet<'a>) {
        let flow = &self.beyond.flow;
        self.within = within.unwrap_or(self.within);
        match self.here {
            Some(here) => draw_items(
                &flow.items,
                &flow.blocks,
                here,
                self.within,
                &mut self.inner,
                out,
            ),
            None => {
                for inner in &mut self.inner {
                    inner.draw_items(None, out);
                }
            }
        }
    }

    /// Draws what floats in it.
    pub fn draw_floats(&mut self, out: &mut Sheet<'a>) {
        let floats = &self.beyond.flow.floats;
        if let Some(passed) = out.before {
            let passed = passed.get(&self.beyond.name);
            for (at, float) in floats.iter().enumerate() {
                let all = float.items.len();
                let cursor = passed.map(|passed| passed.floats.get(at).copied());
                let here = match cursor {
                    Some(cursor) => cursor.unwrap_or_default().before(0.0),
                    None => Here::all(all, 0.0),
                };
                emit(&float.items, &float.blocks, here, &mut Vec::new(), out);
            }
        } else if let Some((top, column)) = self.column {
            beside(floats, &mut self.floats, out, top, column);
        }
        for inner in &mut self.inner {
            inner.draw_floats(out);
        }
    }

    /// Whether there is something of it on the pages to come, or beside it.
    pub fn is_going(&mut self) -> bool {
        self.inner.retain_mut(Going::is_going);
        let floats = &self.beyond.flow.floats;
        self.next.0 < self.beyond.flow.items.len()
            || !self.inner.is_empty()
            || super::unfinished(&self.floats, floats)
    }

    /// Calls `visit` with the number of the box that it is the content of, and with those
    /// of all that goes on in it.
    pub fn each(&self, visit: &mut dyn FnMut(usize)) {
        visit(self.beyond.name.stamp());
        let floats = self.floats.iter().flat_map(|float| &float.going);
        for inner in self.inner.iter().chain(floats) {
            inner.each(visit);
        }
    }

    /// Notes how far it has got, and all that goes on in it, by the number of each.
    pub fn note(&self, passed: &mut BTreeMap<Name, Passed>) {
        let own = Passed {
            place: self.place,
            next: self.next,
            column: self.column,
            within: self.within,
            floats: self.floats.iter().map(|float| float.cursor).collect(),
        };
        passed.insert(self.beyond.name, own);
        let floats = self.floats.iter().flat_map(|float| &float.going);
        for inner in self.inner.iter().chain(floats) {
            inner.note(passed);
        }
    }
}

/// What was going on beside some items when the pages that are done ended, which `passed` is
/// of.
pub(super) fn resume<'a>(items: &'a [Item], passed: &BTreeMap<Name, Passed>) -> Vec<Going<'a>> {
    let mut going = Vec::new();
    if passed.is_empty() {
        return going;
    }
    for (at, item) in items.iter().enumerate() {
        let from = going.len();
        match &item.kind {
            ItemKind::Beyond(beyond) => going.extend(passed.get(&beyond.name).map(|was| Going {
                next: was.next,
                column: was.column,
                within: was.within,
                floats: resume_floats(&beyond.flow.floats, &was.floats, passed),
                inner: resume(&beyond.flow.items, passed),
                ..Going::new(beyond, at, was.place)
            })),
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                going.extend(resume(&band.items, passed));
            }
            ItemKind::Line(line) => {
                for placed in &line.boxes {
                    going.extend(resume(&placed.items, passed));
                }
            }
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
        if !matches!(item.kind, ItemKind::Beyond(_)) {
            for inner in going.iter_mut().skip(from) {
                (inner.at, inner.is_in) = (at, true);
            }
        }
    }
    going
}

/// The same of floats, of which the pages that are done have what `cursors` say.
pub(super) fn resume_floats<'a>(
    records: &'a [FloatRecord],
    cursors: &[FloatCursor],
    passed: &BTreeMap<Name, Passed>,
) -> Vec<Drawn<'a>> {
    let cursors = cursors
        .iter()
        .copied()
        .map(Some)
        .chain(std::iter::repeat(None));
    let drawn = records.iter().zip(cursors).map(|(record, cursor)| Drawn {
        cursor: cursor.unwrap_or_default(),
        going: resume(&record.items, passed),
    });
    drawn.collect()
}
