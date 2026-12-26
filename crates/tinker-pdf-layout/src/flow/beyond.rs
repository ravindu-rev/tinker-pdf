//! What a box holds past the height that it has, where nothing cuts it off.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! A box with a `height`, or one that a `max-height` holds to less than its content comes
//! to, ends where that has it end, and what is after it begins there (CSS 2.2 §10.6.3 and
//! §10.7). Its content goes on past its edge and is painted all the same (§11.1): over what
//! is after the box, as text is over every ground, while the grounds and the borders in it
//! are under those of the boxes after it, being before them in the document (Appendix E).
//!
//! **What pages make of it is `css-break-3` §2.1's**: *"content overflowing the content edge
//! of a fixed-size box is considered parallel to the content after the fixed-size box and
//! follows the normal fragmentation rules"*. So it is a flow of its own beside the one that
//! the box is in, which [`crate::fragment`] cuts as it does the column, by the same rules
//! and on the same pages, and which goes on over as many as it takes whatever the column
//! does. In the column it is one item of no height, where the first thing of it is.
//!
//! **A child that the edge goes through is in it as a whole**, and leaves its room in the
//! box: it is one box, whose border and ground nothing cuts there.

use super::{
    each_order, hide, shift, translate, BlockRecord, Builder, FloatRecord, Flow, Item, ItemKind,
    LineBox, EPSILON,
};
use crate::metrics::Metrics;

/// Which flow one is that goes on beside another. No two have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Name {
    /// The content past its height of the box that has this number in the reading order,
    /// which no other box has.
    Past(usize),
    /// The float that has it, where that reaches past the box that it is in ([`fold`]).
    Float(usize),
}

impl Name {
    /// The number of the box.
    pub fn stamp(self) -> usize {
        match self {
            Name::Past(stamp) | Name::Float(stamp) => stamp,
        }
    }
}

/// The content of a box past the box's height ([`ItemKind::Beyond`]).
#[derive(Clone, Debug)]
pub(crate) struct Beyond {
    pub name: Name,
    /// The content, from the top of the item down.
    pub flow: Flow,
    /// Whether a clip cuts all of it off, so that no page is there for its sake.
    pub is_hidden: bool,
    /// How many items and boxes there are in it, with those in others that are in it.
    size: usize,
}

impl Beyond {
    fn new(name: Name, flow: Flow) -> Beyond {
        let own = flow.items.len() + flow.blocks.len();
        let floats = flow.floats.iter();
        let floats = floats.map(|float| float.items.len() + float.blocks.len());
        let inner = flow.items.iter().map(|item| match &item.kind {
            ItemKind::Beyond(inner) => inner.size,
            _ => 0,
        });
        let size = own + floats.sum::<usize>() + inner.sum::<usize>();
        Beyond {
            name,
            flow,
            is_hidden: false,
            size,
        }
    }

    /// [`translate`], which is across alone for what is inside an item.
    pub fn translate(&mut self, dx: f64) {
        translate(&mut self.flow.items, &mut self.flow.blocks, dx, 0.0);
        for float in &mut self.flow.floats {
            translate(&mut float.items, &mut float.blocks, dx, 0.0);
        }
    }

    /// [`shift`].
    pub fn shift(&mut self, dx: f64, dy: f64) {
        let floats = self.flow.floats.iter_mut();
        let floats = floats.map(|float| (&mut float.items, &mut float.blocks));
        for (items, blocks) in floats.chain([(&mut self.flow.items, &mut self.flow.blocks)]) {
            shift(items, dx, dy);
            for record in blocks {
                record.x += dx;
                record.dy += dy;
            }
        }
    }

    /// [`each_order`], with the number that it is known by.
    pub fn each_order(&mut self, visit: &mut dyn FnMut(&mut usize)) {
        let (Name::Past(stamp) | Name::Float(stamp)) = &mut self.name;
        visit(stamp);
        each_order(&mut self.flow.items, visit);
        for float in &mut self.flow.floats {
            each_order(&mut float.items, visit);
        }
    }

    /// [`hide`]: nothing of it is painted, and none of it takes any room on a page.
    pub fn hide(&mut self) {
        self.is_hidden = true;
        hide(&mut self.flow.items, &mut self.flow.blocks, Some(0.0));
        for float in &mut self.flow.floats {
            hide(&mut float.items, &mut float.blocks, Some(0.0));
            (float.top, float.bottom) = (0.0, 0.0);
        }
    }

    /// Cuts it off at `line`, from its own top down, and says whether there was anything
    /// past that: what begins there is hidden, and what the line goes through ends there.
    fn cut_off(&mut self, line: f64) -> bool {
        let items = &mut self.flow.items;
        let is_past = |item: &Item| item.y >= line - EPSILON;
        let keep = items.iter().position(is_past).unwrap_or(items.len());
        let mut reached = keep < items.len();
        self.is_hidden |= keep == 0;
        let (kept, hidden) = items.split_at_mut(keep);
        hide(hidden, &mut [], Some(line));
        reached |= cut_off(kept, line);
        for item in kept {
            if item.y + item.height > line + EPSILON {
                item.height = (line - item.y).max(0.0);
                reached = true;
            }
        }
        for record in &mut self.flow.blocks {
            match record.first {
                Some(first) if first >= keep => record.first = None,
                _ => record.last = record.last.min(keep),
            }
        }
        for float in &mut self.flow.floats {
            reached |= float.bottom > line + EPSILON;
            if float.top >= line - EPSILON {
                hide(&mut float.items, &mut float.blocks, Some(line));
                (float.top, float.bottom) = (line, line);
            }
            if let Some(after) = float.follows.as_mut() {
                *after = (*after).min(keep);
            }
        }
        reached
    }

    /// The first number in the reading order of what is in it.
    fn begins(&mut self) -> Option<usize> {
        let mut records = self
            .flow
            .blocks
            .iter()
            .filter(|block| block.first.is_some());
        let mut first = records.find_map(|block| block.order);
        for item in &mut self.flow.items {
            let mut found = false;
            each_order(std::slice::from_mut(item), &mut |order| {
                first = Some(first.map_or(*order, |first| first.min(*order)));
                found = true;
            });
            if found {
                break;
            }
        }
        first
    }
}

/// Cuts off at `line` what goes on beside some items, or beside those in them, and says
/// whether there was anything past it ([`Beyond::cut_off`]).
///
/// A box that clips has its own content past its height taken out of the column
/// ([`Builder::clip_tail`]). What boxes in it have past theirs it cuts as well, wherever
/// they are in it (`css-overflow-3` §3.1).
pub(super) fn cut_off(items: &mut [Item], line: f64) -> bool {
    let mut reached = false;
    for item in items {
        let line = line - item.y;
        reached |= match &mut item.kind {
            ItemKind::Beyond(beyond) => beyond.cut_off(line),
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                cut_off(&mut band.items, line)
            }
            ItemKind::Line(on) => {
                let line = line - on.baseline;
                let boxes = on.boxes.iter_mut();
                let cut = boxes.map(|placed| cut_off(&mut placed.items, line - placed.dy));
                cut.fold(false, |any, cut| any | cut)
            }
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {
                false
            }
        };
    }
    reached
}

/// How many items and boxes there are beside some items.
pub(super) fn size(items: &[Item]) -> usize {
    let sizes = items.iter().map(|item| match &item.kind {
        ItemKind::Beyond(beyond) => beyond.size,
        _ => 0,
    });
    sizes.sum()
}

/// The first line among some items, or beside them.
pub(super) fn line_in(items: &mut [Item]) -> Option<&mut LineBox> {
    items.iter_mut().find_map(|item| match &mut item.kind {
        ItemKind::Line(line) => Some(&mut **line),
        ItemKind::Beyond(beyond) => line_in(&mut beyond.flow.items),
        _ => None,
    })
}

/// Puts what floats in a box with the rest of what is in it, whose items and records these
/// are: in the band that the box is in, or in the box on a line that it is. Its corner is
/// at `corner` there.
///
/// Its formatting context is the box's own, so that is where it stays, and there is nothing
/// for the page cutter to carry forward. **But one that reaches past `height`, where the
/// band or the box ends, is a flow of its own beside it**, as what the box holds past its
/// height is: a page may end where the band does, and has no room then for the rest.
pub(super) fn fold(
    floats: Vec<FloatRecord>,
    (items, blocks): (&mut Vec<Item>, &mut Vec<BlockRecord>),
    corner: (f64, f64),
    height: f64,
) {
    for mut float in floats {
        translate(&mut float.items, &mut float.blocks, corner.0, corner.1);
        float.top += corner.1;
        float.bottom += corner.1;
        let stamp = float.blocks.first().and_then(|block| block.order);
        let is_past = float.follows.is_none() && float.bottom > height + EPSILON;
        if let Some(stamp) = stamp.filter(|_| is_past) {
            let top = float.top;
            raise(&mut float, top);
            let flow = Flow {
                items: float.items,
                blocks: float.blocks,
                ..Flow::default()
            };
            let kind = ItemKind::Beyond(Box::new(Beyond::new(Name::Float(stamp), flow)));
            items.push(Item {
                y: top,
                height: 0.0,
                kind,
            });
            continue;
        }
        let base = items.len();
        for mut record in float.blocks {
            if let Some(first) = record.first {
                record.first = Some(first + base);
                record.last += base;
            }
            blocks.push(record);
        }
        items.extend(float.items);
    }
}

/// Moves what floats beside items that have been moved up by `top`.
fn raise(float: &mut FloatRecord, top: f64) {
    for item in &mut float.items {
        item.y -= top;
    }
    float.top -= top;
    float.bottom -= top;
}

impl<M: Metrics> Builder<'_, M> {
    /// Has the column go on from `cut`, where the content of the box with the record
    /// `block` ends by its height, and what the box holds past that go on beside it
    /// ([`Beyond`]). Before the box's own there were `floats` in the flow, and `placings`
    /// waiting.
    ///
    /// Never inlined, and a refusal is kept for the next box and not returned
    /// ([`Builder::deferred`]), both for the frame of [`Builder::block`].
    #[inline(never)]
    pub(super) fn go_beyond(&mut self, block: usize, cut: f64, (floats, placings): (usize, usize)) {
        let record = &self.flow.blocks[block];
        let (stamp, Some(first)) = (record.order.unwrap_or_default(), record.first) else {
            return;
        };
        if self.holds_rows(block) {
            self.note_past(block);
            return;
        }
        // Each box of a nest looks at what the ones in it have kept.
        let looked = (self.flow.items.len() - first) + (self.flow.blocks.len() - block);
        if let Err(refusal) = self.budget.spend_layout(looked) {
            self.deferred.get_or_insert(refusal);
            return;
        }
        let is_past = |item: &Item| item.y + item.height > cut + EPSILON;
        let Some(at) = self.flow.items[first..].iter().position(is_past) else {
            return;
        };
        let at = first + at;
        // The outermost child that the edge goes through is the first of them, for boxes
        // are recorded before those in them.
        let holds = |record: &&BlockRecord| {
            let begun = record.first.is_some_and(|first| first <= at);
            begun && at < record.last
        };
        let child = self.flow.blocks[block + 1..].iter().find(holds);
        let start = child.and_then(|child| child.first).unwrap_or(at);
        self.begin_loose(placings);

        let mut flow = Flow {
            items: self.flow.items.split_off(start),
            ..Flow::default()
        };
        let top = flow.items.first().map_or(cut, |item| item.y);
        for item in &mut flow.items {
            item.y -= top;
        }
        let begins = |record: &BlockRecord| record.first >= Some(start);
        let own = &self.flow.blocks[block + 1..];
        let from = block + 1 + own.iter().position(begins).unwrap_or(own.len());
        flow.blocks = self.flow.blocks.split_off(from);
        let mut drawn = 0;
        for record in &mut flow.blocks {
            if let Some(first) = &mut record.first {
                *first -= start;
                record.last -= start;
                drawn = drawn.max(record.last);
            }
        }
        // Room at the end that is of no box in it is not there to be seen.
        while let Some(
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. },
        ) = flow
            .items
            .get(drawn..)
            .and_then(|rest| rest.last())
            .map(|item| &item.kind)
        {
            flow.items.pop();
        }
        let tables = self
            .flow
            .repeats
            .partition_point(|table| table.table < from);
        flow.repeats = self.flow.repeats.split_off(tables);
        for table in &mut flow.repeats {
            table.table -= from;
            table.body = table.body.start - start..table.body.end - start;
            table.end -= start;
        }

        for open in &self.open {
            let record = &mut self.flow.blocks[*open];
            record.last = record.last.min(start);
            record.first = record.first.filter(|first| *first < start);
        }
        self.opened = None;
        if let Some(reached) = &mut self.reached {
            reached.go_back(start);
        }
        self.y = top;
        if !flow.items.is_empty() {
            let mut beyond = Beyond::new(Name::Past(stamp), flow);
            self.take_beside(&mut beyond, start, top, (floats, placings));
            self.emit(0.0, ItemKind::Beyond(Box::new(beyond)), true);
        }
        if cut > top {
            let together = !self.open_avoid.is_empty();
            self.emit(cut - top, ItemKind::Room { together }, true);
        }
        self.move_spanners(start);
    }

    /// Has what floats in the content that `beyond` is of, and what is positioned in it,
    /// go where that goes. The content was the flow's items from the one at `start` on,
    /// whose top is at `top`. A float that all of it is under stays where the flow has it.
    fn take_beside(
        &mut self,
        beyond: &mut Beyond,
        start: usize,
        top: f64,
        (floats, placings): (usize, usize),
    ) {
        let begins = beyond.begins().unwrap_or(usize::MAX);
        let floats = floats.min(self.flow.floats.len());
        for mut float in self.flow.floats.split_off(floats) {
            let order = float.blocks.first().and_then(|block| block.order);
            let is_in_it = match float.follows {
                Some(after) => after > start,
                None => float.top >= top - EPSILON && order.is_some_and(|order| order >= begins),
            };
            if !is_in_it {
                self.flow.floats.push(float);
                continue;
            }
            raise(&mut float, top);
            float.follows = float.follows.map(|after| after - start);
            beyond.flow.floats.push(float);
        }
        for placing in self.placings.iter_mut().skip(placings) {
            placing.go_with(beyond.name.stamp(), begins);
        }
    }
}
