//! What is higher than a page, on each page that it is on.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! A line, a picture and a band in a band have no place in them for a page to end
//! (`css-break-3` §4.1), so a page that has no room for one ends before it and another has it
//! whole. **What no page has room for is gone through all the same**, *"in order to avoid
//! losing content off the edge of the fragmentainer"* (§4.4), and how depends on what is in
//! it:
//!
//! - what holds boxes of its own — a band, and an inline block or an inline table on a line —
//!   is broken between those, as the band is that it is in: each line and each picture in it
//!   is whole on a page, where one has room for it;
//! - a picture, a letter and a formula are **sliced**: each page draws the whole of it, as
//!   much further up as the pages before have had of it, and the page's end cuts it
//!   ([`crate::Page::cuts`]);
//! - an edge is a length, and is as much shorter on each.
//!
//! The first page that has some of what is sliced has it as the document's. On the others
//! it is there again ([`crate::Page::repeated`]), for a letter that is seen on two pages is
//! read once.

use std::collections::BTreeSet;

use super::{
    atomic_on, cost, draw_held, draw_placed, draw_run, frame_line, order, Going, Sheet, Slice,
    Within, EPSILON,
};
use crate::flow::{Abreast, BlockRecord, InlineBox, Item, ItemKind, LineBox};
use crate::{CutFragment, Page, TextRun};

/// Whether no page that is `page` high has room for something of this height.
pub(super) fn is_high(height: f64, page: f64) -> bool {
    height > page + EPSILON
}

/// The boxes that something is of which a page may go through: a band, a box on a line, or
/// one item of a flow.
#[derive(Clone, Copy)]
pub(super) struct Held<'a> {
    pub items: &'a [Item],
    pub blocks: &'a [BlockRecord],
}

impl<'a> From<&'a Abreast> for Held<'a> {
    fn from(band: &'a Abreast) -> Held<'a> {
        Held {
            items: &band.items,
            blocks: &band.blocks,
        }
    }
}

impl<'a> From<&'a InlineBox> for Held<'a> {
    fn from(placed: &'a InlineBox) -> Held<'a> {
        Held {
            items: &placed.items,
            blocks: &placed.blocks,
        }
    }
}

impl<'a> Held<'a> {
    /// One item of a flow, and how far down that is of its own top.
    pub fn of(item: &'a Item) -> (Held<'a>, f64) {
        match &item.kind {
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                (band.as_ref().into(), 0.0)
            }
            _ => {
                let held = Held {
                    items: std::slice::from_ref(item),
                    blocks: &[],
                };
                (held, -item.y)
            }
        }
    }

    /// From where to where the picture is that a box is of, if it is of one.
    pub fn picture(&self, block: &BlockRecord) -> Option<(f64, f64)> {
        let replaced = block.replaced.as_ref()?;
        let top = self.items.get(block.first?)?.y + replaced.top;
        Some((top, top + replaced.height))
    }
}

/// From where to where the letters of a run are, down from the line's baseline: an em over
/// their own and half of one under it, which is no less than a face has in it.
fn letters(run: &TextRun) -> (f64, f64) {
    (run.y - run.font_size, run.y + run.font_size / 2.0)
}

/// Tells `visit` from where to where each thing is, in what is `y` down, that a page does not
/// go through if another that is `page` high has room for it.
pub(super) fn each_whole(held: Held<'_>, y: f64, page: f64, visit: &mut dyn FnMut(f64, f64)) {
    for item in held.items {
        let top = y + item.y;
        let is_high = is_high(item.height, page);
        match &item.kind {
            // A length can be parted, and what goes on beside this is cut by itself.
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Room { .. } | ItemKind::Beyond(_) => {}
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band)
                if is_high =>
            {
                each_whole(band.as_ref().into(), top, page, visit);
            }
            ItemKind::Line(line) if is_high && line.math.is_none() => {
                each_on(line, top + line.baseline, page, visit);
            }
            _ => visit(top, top + item.height),
        }
    }
}

/// The same for what is on a line, whose baseline is at `baseline`.
fn each_on(line: &LineBox, baseline: f64, page: f64, visit: &mut dyn FnMut(f64, f64)) {
    for run in &line.runs {
        let (over, under) = letters(run);
        visit(baseline + over, baseline + under);
    }
    for placed in &line.boxes {
        let top = baseline + placed.dy;
        match is_high(placed.height, page) {
            true => each_whole(placed.into(), top, page, visit),
            false => visit(top, top + placed.height),
        }
    }
}

/// Draws what `window` has of a line that is higher than a page and `top` down what is drawn
/// at `offset`.
pub(super) fn draw_line<'a>(
    line: &'a LineBox,
    (top, height): (f64, f64),
    (offset, window): (f64, Slice),
    within: Within,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    if window.holds(top) {
        frame_line(line, (top + offset, height), within, &mut out.page);
    }
    let baseline = top + line.baseline;
    if line.math.is_some() {
        // One thing, however much is in it.
        sliced((top, top + height), (offset, window), out, |out| {
            super::draw_line(line, baseline + offset, &mut Vec::new(), out);
        });
        return;
    }
    for run in &line.runs {
        let (over, under) = letters(run);
        let place = (baseline + over, baseline + under);
        sliced(place, (offset, window), out, |out| {
            draw_run(run, baseline + offset, out);
        });
    }
    for placed in &line.boxes {
        let top = baseline + placed.dy;
        let begins = window.holds(top);
        if is_high(placed.height, out.height) {
            if begins {
                out.page.atomics.push(atomic_on(placed, baseline + offset));
            }
            let window = window.under(top);
            draw_held(placed.into(), offset + top, window, within, going, out);
        } else if begins {
            draw_placed(line, placed, baseline + offset, going, out);
        }
    }
}

/// Has `draw` draw something that is from `top` to `bottom` down what `window` has some of
/// and is drawn at `offset`: on the page that it begins on, and on each after it that has a
/// slice of it where it is higher than a page.
pub(super) fn sliced<'a>(
    (top, bottom): (f64, f64),
    (offset, window): (f64, Slice),
    out: &mut Sheet<'a>,
    draw: impl FnOnce(&mut Sheet<'a>),
) {
    let begins = window.holds(top);
    if !is_high(bottom - top, out.height) {
        if begins {
            draw(out);
        }
        return;
    }
    if !begins && (top >= window.from || bottom <= window.from + EPSILON) {
        return;
    }
    let mut part = Sheet::endless(Page::default());
    draw(&mut part);
    let mut part = part.page;
    let y = (window.from + offset).max(0.0);
    let end = (window.to + offset).min(out.height);
    let runs = part.runs.iter().map(|run| run.anchor);
    let boxes = part.boxes.iter().map(|part| part.anchor);
    let pictures = part.replaced.iter().map(|part| part.anchor);
    let anchors: BTreeSet<u32> = runs.chain(boxes).chain(pictures).flatten().collect();
    let cuts = anchors.into_iter().map(|anchor| CutFragment {
        anchor,
        y,
        height: (end - y).max(0.0),
    });
    if begins {
        out.page.cuts.extend(cuts);
        out.page.runs.append(&mut part.runs);
        out.page.boxes.append(&mut part.boxes);
        out.page.replaced.append(&mut part.replaced);
        out.page.atomics.append(&mut part.atomics);
        return;
    }
    part.cuts = cuts.collect();
    order(&mut part);
    out.again_cost = out.again_cost.saturating_add(cost(&part));
    out.page.repeated.push(part);
}
