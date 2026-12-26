//! What is out of the flow (CSS 2.2 §9.6), from where the document has it to where it is
//! drawn.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! A positioned box is laid out where it is met, so that its text is read between what is
//! before it and what is after it, and it is **placed when its containing block ends**. A
//! `bottom` is measured from where that is; the top edge of a box is where its margin has it
//! once every margin that collapses with that one is known; and a table's cell is where its
//! row is. Until then the box waits in [`Builder::placings`], and goes with the flow that it
//! is in: what sets a float, a cell, a flex item, a column or a box on a line moves all that
//! waits in it too ([`Builder::adopt`]).
//!
//! **One that is measured by what is not known yet is laid out a second time**: a `height`
//! that is a percentage, a box between a `top` and a `bottom`, and one that is as wide as
//! where it stands leaves it room for, in a flow that has no place yet. The first time says
//! how many numbers its text takes in the reading order, and nothing of it is kept: so what is
//! in it is not laid out twice then ([`Builder::provisional`]), and a nest of such boxes
//! costs what it holds once for each level and not twice as much for each.
//!
//! What is placed against the page is placed when all of the flow is known
//! ([`Builder::settle_page`]), and what is drawn over what is found last: the boxes are a
//! tree, in which one with a `z-index` is a stacking context of its own (Appendix E,
//! [`drawn`]).

use std::iter::Peekable;
use std::rc::Rc;

use tinker_pdf_css::property::{
    AlignItems, Display, Inset, LengthPercentage, MarginValue, MaxSize, MinSize, Position, Side,
    Sides, Size, ZIndex,
};

use super::{
    definite_height, each_order, fold_tails, shift, translate, BlockRecord, Builder, FloatRecord,
    Holder, Item, ItemKind, Reach, Sublayout, EPSILON,
};
use crate::flex;
use crate::fragment;
use crate::metrics::Metrics;
use crate::part::NotInParts;
use crate::position::{corner, heights_in, inset_px, Containing};
use crate::style::{clamp_size, consume, max_length, min_length, Consumed};
use crate::{BoxNode, Content, Refusal};

/// The containing block of what is positioned absolutely in it, while it is open: the page
/// box, which [`Builder::positioned`] begins with, or a box that is positioned itself or is
/// transformed (CSS 2.2 §10.1, `css-transforms-1` §2).
#[derive(Clone, Copy, Debug)]
pub(super) struct Anchor {
    /// Its padding box, as wide as it will be. Its top edge is where that would be if no
    /// margin were to join those over it, and it is as high as its style says, or not known
    /// to be of any height.
    pub rect: Containing,
    /// How many boxes were waiting for their place when it was opened: those after them are
    /// in it.
    from: usize,
    /// Whether it is a table's cell, which is settled with its row
    /// ([`Builder::settle_cell`]).
    is_cell: bool,
    /// Whether it is one because it is transformed.
    turns: bool,
    /// How many flows were put aside when it was opened ([`Builder::aside`]). What is met in
    /// a further one stands somewhere in that, and nothing says yet where that is.
    aside: usize,
}

/// Where the box is that a list of placed ones is in, in the column: its corner, and how far
/// it is drawn from there.
#[derive(Clone, Copy, Default)]
struct Round {
    corner: (f64, f64),
    moved: (f64, f64),
}

impl Anchor {
    /// The initial containing block, which is the page box: everything with no positioned
    /// ancestor is placed against this, which is what makes a `position: absolute` box in a
    /// book with no `position: relative` anywhere in it land where the stylesheet meant.
    pub fn page((width, height): (f64, f64)) -> Anchor {
        Anchor {
            rect: Containing {
                left: 0.0,
                top: 0.0,
                width,
                height: Some(height),
            },
            from: 0,
            is_cell: false,
            turns: false,
            aside: 0,
        }
    }

    /// Whether it is a containing block for what is `fixed` in it as well.
    pub fn turns(&self) -> bool {
        self.turns
    }
}

/// What a waiting box is placed against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Against {
    /// The containing block at this place of [`Builder::positioned`], which has not ended or,
    /// if it is a cell, is not in its row. The first is the page box, which ends with the
    /// document.
    Open(usize),
    /// Nothing any more: [`Placing::place`] is where it is.
    Settled,
}

/// A box that is out of the flow, laid out.
#[derive(Clone, Debug)]
pub(crate) struct Placing {
    /// Its own flow, at `x = 0` and `y = 0`, which are the corner of its margin box.
    items: Vec<Item>,
    /// Its own block records, indexing those items.
    blocks: Vec<BlockRecord>,
    /// The floats in it, which are drawn with it.
    floats: Vec<FloatRecord>,
    /// What is positioned in it, in its own coordinates.
    inner: Vec<Placing>,
    /// How high its flow is.
    laid: f64,
    /// How wide and how high its margin box is, an `auto` margin counted as nothing. The
    /// height is the one it is to have, where its content is higher than that.
    size: (f64, f64),
    /// How far what is in it reaches, where a box that clips is round it.
    extent: Option<Extent>,
    inset: Sides<Inset>,
    /// Which of its margins are `auto`.
    autos: Sides<bool>,
    /// Where it would stand were it in the flow (its **static position**), in the
    /// coordinates of the flow that it is in or of the box that it is in, and where its
    /// corner is once it is settled.
    place: (f64, f64),
    /// How far the boxes round it that are positioned relatively have it moved, which is no
    /// part of where the page cutter finds it (CSS 2.2 §9.4.3).
    moved: (f64, f64),
    against: Against,
    /// The outermost open box of the flow that had not begun when its place was found, and
    /// where that would have begun then: the box and what is in it are where the margins
    /// over them end, and more may join those.
    loose: Option<(usize, f64)>,
    z: ZIndex,
    /// Its number in the reading order, which its text follows and by which two boxes in one
    /// layer are ordered.
    stamp: usize,
    /// [`FloatRecord::within`].
    within: Option<usize>,
    is_fixed: bool,
    /// What it is laid out from again, where the first time was not in what it is to be
    /// measured by.
    again: Option<Rc<Anew>>,
}

/// A box that is out of the flow and that the document has in a line.
#[derive(Clone, Copy)]
pub(super) struct InLine<'n> {
    pub node: &'n BoxNode,
    /// Which of [`Builder::placings`] it is.
    pub placing: usize,
    /// How many pieces of the line's text are before it.
    pub piece: usize,
    pub depth: usize,
}

/// Where what is out of the flow stands that a line is made of, or would be.
pub(super) struct Standing {
    /// The left edge of the box that the lines are in, and the line's top and bottom.
    left: f64,
    top: f64,
    bottom: f64,
    /// Where the line begins and ends across, and whether it is read from the right.
    begins: f64,
    ends: f64,
    is_rtl: bool,
    /// What is on it by its number in the reading order, and how far the line has come with
    /// that.
    reached: Vec<(usize, f64)>,
}

impl Standing {
    /// Where a line would begin at `top`.
    pub fn under(left: f64, top: f64) -> Standing {
        Standing {
            left,
            top,
            bottom: top,
            begins: left,
            ends: left,
            is_rtl: false,
            reached: Vec::new(),
        }
    }

    /// How far across the line has come before the thing with the number `stamp`.
    fn before(&self, stamp: usize) -> f64 {
        let after = self.reached.partition_point(|(order, _)| *order < stamp);
        let last = after.checked_sub(1).and_then(|at| self.reached.get(at));
        last.map_or(self.begins, |(_, x)| *x)
    }
}

/// What a waiting box is laid out from the second time.
#[derive(Debug)]
struct Anew {
    node: BoxNode,
    depth: usize,
    avoid: bool,
}

/// Which layout of a positioned box it is ([`Builder::provisional`]).
#[derive(Clone, Copy)]
enum Time {
    /// The first, which is the only one if it is kept.
    First { is_kept: bool },
    /// The second, which numbers its text from where the first did.
    Second { stamp: usize },
}

/// How far what a box holds reaches from the corner of its margin box.
#[derive(Clone, Copy, Debug)]
pub(super) struct Extent {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Placing {
    /// Where its place begins, down the flow that it is in.
    pub fn top(&self) -> f64 {
        self.place.1
    }

    /// How far a settled box reaches, in the coordinates of the flow that it is in.
    pub(super) fn reaches(&self) -> Option<Extent> {
        let (x, y) = (self.place.0 + self.moved.0, self.place.1 + self.moved.1);
        let own = self.extent.filter(|_| self.against == Against::Settled)?;
        Some(Extent {
            left: own.left + x,
            right: own.right + x,
            top: own.top + y,
            bottom: own.bottom + y,
        })
    }

    /// Whether it, or a box in it, is as `is` says.
    fn any(&self, is: &dyn Fn(&Placing) -> bool) -> bool {
        is(self) || self.inner.iter().any(|inner| inner.any(is))
    }

    /// Every number that it and its text have in the reading order.
    pub fn each_order(&mut self, visit: &mut dyn FnMut(&mut usize)) {
        visit(&mut self.stamp);
        each_order(&mut self.items, visit);
        for float in &mut self.floats {
            each_order(&mut float.items, visit);
        }
        for inner in &mut self.inner {
            inner.each_order(visit);
        }
    }

    /// Has it be on the pages that the content past a box's height goes on over, which that
    /// is known by as `stamp` and whose first number in the reading order is `begins`, if it
    /// is one of the boxes in it and nothing outside says where it is down.
    pub fn go_with(&mut self, stamp: usize, begins: usize) {
        let stands = self.against == Against::Settled || !self.stated().1;
        if self.stamp >= begins && stands && self.within.is_none() {
            self.within = Some(stamp);
        }
    }

    /// Its number in the reading order.
    pub fn stamp(&self) -> usize {
        self.stamp
    }

    /// [`FloatRecord::within`].
    pub fn within(&self) -> Option<usize> {
        self.within
    }

    /// Has it go by the flow that it waits in, which has the content that it stands in as
    /// its own.
    pub fn leave(&mut self) {
        self.within = None;
    }

    /// Whether its insets say where it is across, and whether they say where it is down.
    fn stated(&self) -> (bool, bool) {
        let auto = |side| self.inset.get(side) == Inset::Auto;
        (
            !(auto(Side::Left) && auto(Side::Right)),
            !(auto(Side::Top) && auto(Side::Bottom)),
        )
    }

    /// Whether it would be elsewhere, or of another size, in a containing block like `rect`
    /// of another height.
    fn turns_on_height(&self, rect: &Containing) -> bool {
        let anew = self.again.as_deref().map(|anew| &anew.node);
        if anew.is_some_and(|node| {
            let style = consume(&node.style);
            is_of_a_height(&style, has_its_own_height(node, &style))
        }) {
            return true;
        }
        let down = |height: Option<f64>| {
            let rect = Containing { height, ..*rect };
            corner(&self.inset, &self.autos, &rect, self.place, self.size).1
        };
        down(rect.height) != down(rect.height.map(|height| height + 1000.0))
    }

    /// Its records, where `at` is its corner and `moved` how far it is drawn from there.
    fn record(self, at: (f64, f64), moved: (f64, f64)) -> impl Iterator<Item = FloatRecord> {
        let own = FloatRecord {
            items: self.items,
            blocks: self.blocks,
            top: 0.0,
            bottom: self.laid,
            pushable: false,
            follows: None,
            stamp: 0,
            within: None,
        };
        let (stamp, within) = (self.stamp, self.within);
        std::iter::once(own)
            .chain(self.floats)
            .map(move |mut record| {
                (record.stamp, record.within) = (stamp, within);
                translate(&mut record.items, &mut record.blocks, at.0, at.1);
                record.top += at.1;
                record.bottom += at.1;
                if moved != (0.0, 0.0) {
                    shift(&mut record.items, moved.0, moved.1);
                    for block in &mut record.blocks {
                        block.x += moved.0;
                        block.dy += moved.1;
                    }
                }
                // Pushing it is moving it, and where it is is what its style says.
                record.pushable = false;
                record
            })
    }
}

/// Whether a positioned box is sized by how high its containing block is: by a percentage
/// of that, or by what a `top` and a `bottom` leave of it (CSS 2.2 §10.5, §10.6.4).
fn is_of_a_height(style: &Consumed, has_its_own: bool) -> bool {
    let percent = |length: LengthPercentage| matches!(length, LengthPercentage::Percent(_));
    let between = style.inset.top != Inset::Auto && style.inset.bottom != Inset::Auto;
    let height = match style.height {
        Size::Length(length) => percent(length),
        Size::Auto => between && !has_its_own,
    };
    height
        || matches!(style.min_height, MinSize::Length(length) if percent(length))
        || matches!(style.max_height, MaxSize::Length(length) if percent(length))
}

/// Whether a box would be a block in the flow, were it in that (§9.2.1): its `display` says so,
/// which `position` makes a block's whatever it is (§9.7).
fn is_block_level(node: &BoxNode) -> bool {
    !matches!(
        node.style.display,
        Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineMath
    )
}

/// Whether a positioned box is as wide as its content where that fits into what is left of
/// its containing block after where it stands in the flow, no inset saying where it is
/// (§10.3.7).
fn is_of_its_place(node: &BoxNode, style: &Consumed) -> bool {
    style.width == Size::Auto
        && style.inset.left == Inset::Auto
        && style.inset.right == Inset::Auto
        && !matches!(node.content, Content::Replaced(_))
}

/// Whether a box has a height of its own where none is stated, whatever its insets leave: a
/// picture has its picture's, and a table its rows' (`css-position-3` §4.2).
pub(super) fn has_its_own_height(node: &BoxNode, style: &Consumed) -> bool {
    matches!(node.content, Content::Replaced(_)) || style.is_table()
}

/// What a box has round the containing block that it is of what is positioned in it: its
/// border, and nothing where it is a table, whose `position` is that of the box round it and
/// its captions (§17.4).
fn outside(style: &Consumed) -> Sides<f64> {
    match style.is_table() {
        true => Sides::all(0.0),
        false => style.border_width,
    }
}

impl<M: Metrics> Builder<'_, M> {
    /// Opens the containing block that a box is of what is positioned absolutely in it, `x`
    /// and `width` its border box: its **padding box**, which §10.1 says in as many words
    /// ([`outside`]).
    #[inline(never)]
    pub(super) fn open_anchor(
        &mut self,
        style: &Consumed,
        (x, width): (f64, f64),
        containing: f64,
        is_cell: bool,
    ) {
        let border = outside(style);
        // A table's cell and a table are no less high than they say, and may be higher.
        let stated = definite_height(style).filter(|_| !is_cell && !style.is_table());
        let height = stated.map(|height| {
            let least = min_length(style.min_height, None);
            let most = max_length(style.max_height, None);
            clamp_size(height, least, most)
                + style.padding_px(Side::Top, containing)
                + style.padding_px(Side::Bottom, containing)
        });
        self.positioned.push(Anchor {
            rect: Containing {
                left: x + border.left,
                top: self.cursor() + border.top,
                width: (width - border.left - border.right).max(0.0),
                height,
            },
            from: self.placings.len(),
            is_cell,
            turns: style.transformed(),
            aside: self.aside,
        });
    }

    /// One absolutely positioned or fixed box, CSS 2.2 §9.6, laid out where the document has
    /// it: at `x`, were it in the flow, and at the cursor.
    ///
    /// **`fixed` is not a degradation here.** §9.6.1: *"in the case of paged media, fixed
    /// boxes are repeated on every page, and are fixed with respect to the page box"*. That
    /// is the specification's own paged answer, it is what a stylesheet asking for a running
    /// header meant, and it is what this does.
    pub(super) fn positioned_box(
        &mut self,
        node: &BoxNode,
        x: f64,
        depth: usize,
        avoid: bool,
    ) -> Result<(), Refusal> {
        if depth > self.limits.max_depth {
            return Err(Refusal::TooDeep { depth });
        }
        if self.trial {
            // What is out of the flow has no part in how wide or how high that is.
            return Ok(());
        }
        self.budget.spend_box()?;
        // §9.6.1 again: `fixed`'s containing block is the page box and `absolute`'s is the
        // nearest positioned ancestor, which is what the stack's last entry is. The initial
        // containing block sits at the bottom of that stack, so `absolute` with no positioned
        // ancestor anywhere falls out of the same expression rather than a special case.
        let is_fixed = node.style.position == Position::Fixed;
        let at = match is_fixed {
            true => 0,
            false => self.positioned.len().saturating_sub(1),
        };
        let Some(anchor) = self.positioned.get(at).copied() else {
            return Ok(());
        };
        self.may_be_positioned(node, is_fixed, at)?;
        let before = match anchor.aside == self.aside {
            true => x - anchor.rect.left,
            false => x.max(0.0),
        };
        // A formula is kept from the trial that it is first laid out in, and with it what a
        // box in it is measured by: the width that was tried of what is round the formula.
        let is_tried = at > 0 && self.tried.is_some_and(|aside| anchor.aside <= aside);
        let is_kept = !is_tried && !self.is_of_no_size_yet(node, &anchor);
        let time = Time::First { is_kept };
        let mut placing = self.lay_out_placing(node, &anchor.rect, before, time, depth, avoid)?;
        if !is_kept && !self.provisional {
            // Each is a box more that is held.
            for _ in 0..boxes_of(node) {
                self.budget.spend_box()?;
            }
            placing.again = Some(Rc::new(Anew {
                node: node.clone(),
                depth,
                avoid,
            }));
        }
        placing.against = Against::Open(at);
        placing.place = (x, self.cursor());
        placing.loose = self.standing();
        placing.is_fixed = is_fixed;
        self.placings.push(placing);
        Ok(())
    }

    /// Whether a box is measured by what is not known yet: by how high its containing block
    /// is, or by how far from that one's left edge it stands.
    #[inline(never)]
    fn is_of_no_size_yet(&self, node: &BoxNode, anchor: &Anchor) -> bool {
        let is_elsewhere = anchor.aside != self.aside;
        if anchor.rect.height.is_some() && !is_elsewhere {
            return false;
        }
        let style = consume(&node.style);
        if is_elsewhere && is_of_its_place(node, &style) {
            return true;
        }
        anchor.rect.height.is_none() && is_of_a_height(&style, has_its_own_height(node, &style))
    }

    /// Lays out a box that is out of the flow in its containing block `rect`, in which it
    /// would stand `before` from the left were it in the flow: as wide as §10.3.7 says, and
    /// as high as §10.6.4 does where `rect` is of a height.
    fn lay_out_placing(
        &mut self,
        node: &BoxNode,
        rect: &Containing,
        before: f64,
        time: Time,
        depth: usize,
        avoid: bool,
    ) -> Result<Placing, Refusal> {
        let mut style = Box::new(self.style_of(node));
        let has_its_own = has_its_own_height(node, &style);
        style.percentages_of(rect.width);
        match rect.height {
            Some(height) => heights_in(&mut style, height, rect.width, !has_its_own),
            None => style.take_content_heights(rect.width),
        }
        // §10.3.7: with **both** `left` and `right` stated and `width: auto` the box fills
        // between them; otherwise the width is shrink-to-fit, which is a float's own rule and
        // therefore a float's own function. What it has to fit into is what its inset leaves,
        // or where it would stand in the flow does.
        let inset = |side| inset_px(style.inset.get(side), Some(rect.width));
        let is_picture = matches!(node.content, Content::Replaced(_));
        let width = match (style.width, inset(Side::Left), inset(Side::Right)) {
            (Size::Auto, Some(left), Some(right)) if !is_picture => {
                (rect.width - left - right).max(0.0)
            }
            (_, left, right) => {
                let room = rect.width - left.or(right).unwrap_or(before);
                self.float_width(node, &style, rect.width, depth, avoid, Some(room))?
            }
        };
        let is_kept = match time {
            Time::First { is_kept } => is_kept,
            Time::Second { stamp } => {
                self.sequence = stamp.saturating_sub(1);
                true
            }
        };
        let stamp = self.order();

        self.placed = true;
        self.holder = Some(Holder::Wide(rect.width));
        self.tall = rect.height;
        // What is thrown away has nothing to report.
        let warnings = (!is_kept).then(|| Box::new(std::mem::take(&mut self.warnings)));
        let round = self.provisional;
        self.provisional |= !is_kept;
        let laid = self.apart(node, width, depth, avoid);
        self.provisional = round;
        if let Some(warnings) = warnings {
            self.warnings = *warnings;
        }
        Ok(self.placing(&style, laid?, (width, rect.width), has_its_own, stamp))
    }

    /// A box that is laid out, `width` wide with its margins in a containing block of the
    /// second width, and for which no place is found yet.
    #[inline(never)]
    fn placing(
        &self,
        style: &Consumed,
        sub: Sublayout,
        (width, containing): (f64, f64),
        has_its_own: bool,
        stamp: usize,
    ) -> Placing {
        let Sublayout {
            mut items,
            mut blocks,
            floats,
            placings: inner,
            height: laid,
        } = sub;
        // A positioned box is broken over pages as a float taller than a page is, so its
        // hidden tails are folded for the float's reason.
        let floats = fold_tails(&mut items, &mut blocks, floats);
        let edges = |side| {
            style.margin_px(side, containing)
                + style.padding_px(side, containing)
                + style.border_width.get(side)
        };
        let height = match definite_height(style).filter(|_| !has_its_own) {
            Some(height) => {
                let least = min_length(style.min_height, None);
                let most = max_length(style.max_height, None);
                clamp_size(height, least, most) + edges(Side::Top) + edges(Side::Bottom)
            }
            None => laid,
        };
        let auto = |side| style.margin.get(side) == MarginValue::Auto;
        let mut placing = Placing {
            items,
            blocks,
            floats,
            inner,
            laid,
            size: (width, height),
            extent: None,
            inset: style.inset,
            autos: Sides {
                top: auto(Side::Top),
                right: auto(Side::Right),
                bottom: auto(Side::Bottom),
                left: auto(Side::Left),
            },
            place: (0.0, 0.0),
            moved: (0.0, 0.0),
            against: Against::Settled,
            loose: None,
            z: style.z_index,
            stamp,
            within: None,
            is_fixed: false,
            again: None,
        };
        if !self.clipped.is_empty() {
            placing.extent = Some(extent(&placing));
        }
        placing
    }

    /// Where what stands on the last line stands, which is `room` wide from the second place
    /// on in the box that has the lines, whose left edge the first is.
    #[inline(never)]
    pub(super) fn on_line(&self, (left, x, room): (f64, f64, f64), is_rtl: bool) -> Standing {
        let mut on = Standing {
            is_rtl,
            ..Standing::under(left, self.y)
        };
        let Some(Item { y, height, kind }) = self.flow.items.last() else {
            return on;
        };
        (on.top, on.bottom) = (*y, y + height);
        let ItemKind::Line(line) = kind else {
            return on;
        };
        let units = line.boxes.iter().map(|placed| &placed.unit);
        let mut parts: Vec<(usize, f64, f64)> = line
            .runs
            .iter()
            .chain(units)
            .map(|run| (run.order, run.x, run.x + run.width))
            .collect();
        crate::sort::by_key(&mut parts, |(order, ..)| *order);
        // A line with nothing on it that is seen begins where its room does.
        let begins = parts.iter().map(|(_, left, _)| *left);
        let ends = parts.iter().map(|(.., right)| *right);
        (on.begins, on.ends) = match (parts.is_empty(), is_rtl) {
            (true, false) => (x, x),
            (true, true) => (x + room, x + room),
            _ => (
                begins.fold(f64::INFINITY, f64::min),
                ends.fold(f64::NEG_INFINITY, f64::max),
            ),
        };
        let mut reached = f64::NEG_INFINITY;
        for (order, _, right) in parts {
            reached = reached.max(right);
            on.reached.push((order, reached));
        }
        on
    }

    /// Has a box that is out of the flow stand where it would be were it in the line, where
    /// its insets leave it there (§10.3.7 and §10.6.4). A box of the line's own kind would be
    /// on it, after what is before it there, and its **static-position rectangle** is as high
    /// as the line (`css-position-3` §3.5.2). A block would break the line, and be under it at
    /// the left edge of the box that the lines are in, or over them where it comes first, as
    /// `is_after` says.
    ///
    /// One that is as wide as its content where there is room for that has less room here than
    /// where the lines begin, and may have to be laid out again for it.
    pub(super) fn stand_on(
        &mut self,
        one: &InLine<'_>,
        on: &Standing,
        is_after: bool,
    ) -> Result<(), Refusal> {
        let style = consume(&one.node.style);
        let Some(placing) = self.placings.get_mut(one.placing) else {
            return Ok(());
        };
        let along = on.before(placing.stamp);
        let place = match (is_block_level(one.node), on.is_rtl) {
            (true, _) => (on.left, if is_after { on.bottom } else { on.top }),
            (false, false) => (along, on.top),
            // As far from the end that it is read from, and to the left of there.
            (false, true) => (on.begins + on.ends - along - placing.size.0, on.top),
        };
        placing.place = place;
        placing.loose = None;
        let Against::Open(at) = placing.against else {
            return Ok(());
        };
        let rect = self.positioned.get(at).map(|anchor| anchor.rect);
        let room = rect.map_or(f64::INFINITY, |rect| rect.width - (place.0 - rect.left));
        let is_too_wide = placing.size.0 > room + EPSILON;
        if is_too_wide && placing.again.is_none() && is_of_its_place(one.node, &style) {
            for _ in 0..boxes_of(one.node) {
                self.budget.spend_box()?;
            }
            placing.again = Some(Rc::new(Anew {
                node: one.node.clone(),
                depth: one.depth,
                avoid: false,
            }));
        }
        Ok(())
    }

    /// The outermost open box of the flow that has not begun, and where it would begin now.
    ///
    /// The boxes that are open begin with the first item in the innermost of them, so those
    /// that have are the outer ones.
    pub(super) fn standing(&self) -> Option<(usize, f64)> {
        let records = &self.flow.blocks;
        let begun = self
            .open
            .partition_point(|block| records.get(*block).is_some_and(|r| r.first.is_some()));
        self.open.get(begun).map(|block| (*block, self.cursor()))
    }

    /// Moves what stands in a box that had not begun to where that has begun since.
    pub(super) fn begin_loose(&mut self, from: usize) {
        for placing in self.placings.iter_mut().skip(from) {
            let Some((block, assumed)) = placing.loose else {
                continue;
            };
            let first = self.flow.blocks.get(block).and_then(|record| record.first);
            if let Some(item) = first.and_then(|first| self.flow.items.get(first)) {
                placing.place.1 += item.y - assumed;
                placing.loose = None;
            }
        }
    }

    /// The same when a flow has ended, in which nothing begins any more.
    pub(super) fn end_loose(&mut self) {
        self.begin_loose(0);
        for placing in &mut self.placings {
            placing.loose = None;
        }
    }

    /// Has what waits in a flow of its own wait in this one, in which that is at `x` and `y`.
    pub(super) fn adopt(&mut self, placings: Vec<Placing>, x: f64, y: f64) {
        if self.trial {
            return;
        }
        for mut placing in placings {
            placing.place.0 += x;
            placing.place.1 += y;
            placing.loose = None;
            self.placings.push(placing);
        }
    }

    /// The same of a flex item, which is at `(x, y)` in the line that comes next.
    pub(super) fn adopt_from(&mut self, laid: &mut Option<Sublayout>, (x, y): (f64, f64)) {
        if let Some(sub) = laid {
            let placings = std::mem::take(&mut sub.placings);
            self.adopt(placings, x, self.y + y);
        }
    }

    /// The same for a flow that nothing but this is in, which leaves none of itself here: at
    /// `x` and the cursor.
    pub(super) fn adopt_alone(&mut self, placings: Vec<Placing>, x: f64) {
        let (from, loose) = (self.placings.len(), self.standing());
        self.adopt(placings, x, self.cursor());
        for placing in self.placings.iter_mut().skip(from) {
            placing.loose = loose;
        }
    }

    /// Has what is out of the flow in the innermost containing block move with it, which is a
    /// box that is positioned relatively (§9.4.3).
    pub(super) fn move_placed(&mut self, dx: f64, dy: f64) {
        let from = self.positioned.last().map_or(0, |anchor| anchor.from);
        for placing in self.placings.iter_mut().skip(from) {
            placing.moved.0 += dx;
            placing.moved.1 += dy;
        }
    }

    /// Places what waits for the box that ends here, which is the innermost containing block
    /// and has its record at `block`.
    ///
    /// Never inlined, and a refusal is kept for the next box and not returned
    /// ([`Builder::deferred`]), both for the frame of [`Builder::block`].
    #[inline(never)]
    pub(super) fn settle_block(&mut self, style: &Consumed, block: usize) {
        let Some(anchor) = self.positioned.last().copied() else {
            return;
        };
        if anchor.is_cell || anchor.from >= self.placings.len() {
            return;
        }
        let border = outside(style);
        let record = self.flow.blocks.get(block);
        let first = record.and_then(|record| self.flow.items.get(record.first?));
        let top = first.map_or(self.cursor(), |item| item.y) + border.top;
        let loose = match first {
            Some(_) => None,
            None => self.standing(),
        };
        let ends = (self.y - border.bottom - top).max(0.0);
        let rect = Containing {
            top,
            height: anchor.rect.height.or(Some(ends)),
            ..anchor.rect
        };
        let at = self.positioned.len() - 1;
        if anchor.rect.height.is_none() && self.holds_rows(block) {
            // How high it is with the rows to come is what a part of a table does not know.
            let waiting = self.placings.iter().skip(anchor.from);
            let mut waiting = waiting.filter(|placing| placing.against == Against::Open(at));
            if let Some(placing) = waiting.find(|placing| placing.turns_on_height(&rect)) {
                let anchor = placing.blocks.first().and_then(|block| block.anchor);
                self.refuse_parts(NotInParts::Height(anchor));
                return;
            }
        }
        self.settle(at, anchor.from, rect, loose);
    }

    /// Places what waits for a cell of a table, which are those from `from` on: its border
    /// box is `width` by `height` at `(x, y)`.
    pub(super) fn settle_cell(
        &mut self,
        from: usize,
        border: &Sides<f64>,
        (x, y): (f64, f64),
        (width, height): (f64, f64),
    ) {
        let rect = Containing {
            left: x + border.left,
            top: y + border.top,
            width: (width - border.left - border.right).max(0.0),
            height: Some((height - border.top - border.bottom).max(0.0)),
        };
        // Its place in the stack is that of the next one: the cell has left it.
        self.settle(self.positioned.len(), from, rect, None);
    }

    /// Places what waits for the containing block at `at`, whose padding box is `rect` and
    /// which stands where `loose` says if nothing in it had it begin.
    fn settle(&mut self, at: usize, from: usize, rect: Containing, loose: Option<(usize, f64)>) {
        self.begin_loose(from);
        for index in from..self.placings.len() {
            let Some(placing) = self.placings.get_mut(index) else {
                return;
            };
            if placing.against != Against::Open(at) {
                continue;
            }
            let again = placing.again.take();
            if let Some(refusal) = again.and_then(|anew| self.place_anew(index, &anew, &rect)) {
                self.deferred.get_or_insert(refusal);
                return;
            }
            let Some(placing) = self.placings.get_mut(index) else {
                return;
            };
            if placing.stated().1 {
                placing.loose = loose;
            }
            placing.place = corner(
                &placing.inset,
                &placing.autos,
                &rect,
                placing.place,
                placing.size,
            );
            placing.against = Against::Settled;
        }
    }

    /// Places what waits for the page box, which is all that still does when the flow has
    /// ended, and says where the pages begin if it is cut into some.
    pub(super) fn settle_page(&mut self, paginate: bool) {
        // Where the flow has a box that is on every page is where that is on the page which
        // it is met on.
        let stands_there = |placing: &Placing| placing.is_fixed && !placing.stated().1;
        self.flow.stands = self.placings.iter().any(|one| one.any(&stands_there));
        let known = self.mark().map(|mark| mark.tops.clone());
        let tops = match paginate && self.flow.stands {
            true => known.unwrap_or_else(|| fragment::tops(&self.flow, self.page.1)),
            false => Vec::new(),
        };
        self.settle_in_page(Round::default(), &tops);
    }

    /// Places what waits for the page box of the boxes that wait, which are in the box that
    /// `round` is of, and then what does of those in each of them.
    fn settle_in_page(&mut self, round: Round, tops: &[f64]) {
        let Round { corner, moved } = round;
        let page = Anchor::page(self.page).rect;
        let rect = Containing {
            left: page.left - corner.0,
            top: page.top - corner.1,
            ..page
        };
        let waits = |placing: &&mut Placing| placing.against == Against::Open(0);
        for placing in self.placings.iter_mut().filter(waits) {
            // What is positioned relatively round it moves where it stands in the flow, and
            // not what its insets say of the page.
            let (across, down) = placing.stated();
            if across {
                placing.moved.0 = -moved.0;
            }
            if down {
                placing.moved.1 = -moved.1;
            } else if placing.is_fixed {
                let y = corner.1 + placing.place.1;
                placing.place.1 += on_its_page(tops, y, self.page.1) - y;
            }
        }
        self.settle(0, 0, rect, None);
        for index in 0..self.placings.len() {
            let Some(placing) = self.placings.get_mut(index) else {
                return;
            };
            if placing.inner.is_empty() {
                continue;
            }
            let round = Round {
                corner: (corner.0 + placing.place.0, corner.1 + placing.place.1),
                moved: (moved.0 + placing.moved.0, moved.1 + placing.moved.1),
            };
            let inner = std::mem::take(&mut placing.inner);
            let outer = std::mem::replace(&mut self.placings, inner);
            self.settle_in_page(round, tops);
            let inner = std::mem::replace(&mut self.placings, outer);
            if let Some(placing) = self.placings.get_mut(index) {
                placing.inner = inner;
            }
        }
    }

    /// Lays a waiting box out again in what its containing block has turned out to be. Its
    /// text is numbered as it was. Returns a refusal that this met.
    fn place_anew(&mut self, index: usize, anew: &Anew, rect: &Containing) -> Option<Refusal> {
        let placing = self.placings.get(index)?;
        let before = placing.place.0 - rect.left;
        let time = Time::Second {
            stamp: placing.stamp,
        };
        let resume = self.sequence;
        let laid = self.lay_out_placing(&anew.node, rect, before, time, anew.depth, anew.avoid);
        self.sequence = self.sequence.max(resume);
        let laid = match laid {
            Ok(laid) => laid,
            Err(refusal) => return Some(refusal),
        };
        let placing = self.placings.get_mut(index)?;
        *placing = Placing {
            place: placing.place,
            moved: placing.moved,
            against: placing.against,
            loose: placing.loose,
            within: placing.within,
            is_fixed: placing.is_fixed,
            ..laid
        };
        None
    }

    /// Lays out the children of a flex container that are out of the flow and that the
    /// document has before its item `at`, and notes which of what waits they are and how
    /// each is aligned: they take no part in how the items are laid out (`css-flexbox-1`
    /// §4.1).
    pub(super) fn flex_apart<'n>(
        &mut self,
        apart: &mut Peekable<impl Iterator<Item = (usize, &'n BoxNode)>>,
        at: usize,
        style: &Consumed,
        content_x: f64,
        (depth, avoid): (usize, bool),
        met: &mut Vec<(usize, AlignItems)>,
    ) -> Result<(), Refusal> {
        while let Some((_, child)) = apart.next_if(|(before, _)| *before <= at) {
            let index = self.placings.len();
            self.positioned_box(child, content_x, depth, avoid)?;
            if self.placings.len() > index {
                let align = flex::self_alignment(child.style.align_self, style.align_items);
                met.push((index, align));
            }
        }
        Ok(())
    }

    /// Where the children that [`Builder::flex_apart`] laid out would stand in the flow,
    /// which is where each would as the container's only item (§4.1), the container's content
    /// box `main` long and `cross` across. An `auto` margin is nothing.
    #[inline(never)]
    pub(super) fn stand_as_items(
        &mut self,
        met: &[(usize, AlignItems)],
        style: &Consumed,
        main: f64,
        cross: f64,
    ) {
        let row = style.flex_direction.is_row();
        for &(index, align) in met {
            let Some(placing) = self.placings.get_mut(index) else {
                continue;
            };
            let (own_main, own_cross) = match row {
                true => placing.size,
                false => (placing.size.1, placing.size.0),
            };
            let (offset, _) = flex::justify(style.justify_content, main - own_main, 1);
            let along = flex::main_position(style.flex_direction, offset, own_main, main);
            let inside = flex::align(align, cross, own_cross, 0.0, 0.0);
            let over = flex::cross_position(style.flex_wrap, inside, own_cross, cross);
            let (x, y) = match row {
                true => (along, over),
                false => (over, along),
            };
            placing.place.0 += x;
            placing.place.1 += y;
        }
    }
}

/// How many boxes a tree is of.
fn boxes_of(node: &BoxNode) -> usize {
    let (mut count, mut waiting) = (0usize, vec![node]);
    while let Some(node) = waiting.pop() {
        count = count.saturating_add(1);
        if let Content::Children(children) = &node.content {
            waiting.extend(children);
        }
    }
    count
}

/// How far what a box holds reaches from its corner: its flow, the floats in it and what is
/// settled in it, whose own reach is known.
#[inline(never)]
fn extent(placing: &Placing) -> Extent {
    let (mut across, mut down) = (Reach::default(), Reach::default());
    let mut held = |items: &[Item], blocks: &[BlockRecord]| {
        across.items(items);
        for record in blocks.iter().filter(|record| record.first.is_some()) {
            across.span(record.x, record.x + record.width);
        }
        for item in items {
            if !matches!(item.kind, ItemKind::Margin(_)) {
                down.span(item.y, item.y + item.height);
            }
        }
    };
    held(&placing.items, &placing.blocks);
    for float in &placing.floats {
        held(&float.items, &float.blocks);
    }
    for inner in placing.inner.iter().filter_map(Placing::reaches) {
        across.span(inner.left, inner.right);
        down.span(inner.top, inner.bottom);
    }
    Extent {
        left: across.lo,
        right: across.hi,
        top: down.lo,
        bottom: down.hi,
    }
}

/// Where `y` of the column is on the page that it is on, the pages being `height` high and
/// beginning at `tops`; and `y` itself where there are none.
fn on_its_page(tops: &[f64], y: f64, height: f64) -> f64 {
    let after = tops.partition_point(|top| *top <= y);
    match after.checked_sub(1).and_then(|at| tops.get(at)) {
        // Between what is on one page and what is on the next, whose top that is.
        Some(top) if y - top >= height && after < tops.len() => 0.0,
        Some(top) => y - top,
        None => y,
    }
}

/// A box of a stacking context, which are painted by their layers and in one layer as the
/// document has them.
struct Member {
    layer: i32,
    placing: Placing,
    /// Where it is itself.
    stands: Round,
    /// Whether it or a box round it is on every page.
    is_fixed: bool,
}

/// What is out of the flow as it is drawn: the boxes that are where the document has them,
/// and those that are on every page (§9.6.1), each list in the order it is painted in.
///
/// **CSS 2.2 Appendix E's order of the positioned boxes.** A box with a `z-index` holds every
/// one that is positioned in it, whatever the layers of those are, and one whose `z-index` is
/// `auto` holds none: they are painted with it, by their own layers, in the context that it
/// is in.
pub(super) fn drawn(placings: Vec<Placing>) -> [Vec<FloatRecord>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let mut contexts = vec![members(placings, Round::default(), false).into_iter()];
    while let Some(context) = contexts.last_mut() {
        let Some(member) = context.next() else {
            contexts.pop();
            continue;
        };
        let Member {
            mut placing,
            stands,
            is_fixed,
            ..
        } = member;
        let inner = std::mem::take(&mut placing.inner);
        let [apart, everywhere] = &mut out;
        let list = match is_fixed {
            true => everywhere,
            false => apart,
        };
        list.extend(placing.record(stands.corner, stands.moved));
        if !inner.is_empty() {
            contexts.push(members(inner, stands, is_fixed).into_iter());
        }
    }
    out
}

/// The boxes of one stacking context, in the order they are painted in: those of `placings`,
/// which are in the box that `round` is of, and in each that holds no context of its own
/// those that are in it. What is in a box that `is_fixed` is on every page as that is.
fn members(placings: Vec<Placing>, round: Round, is_fixed: bool) -> Vec<Member> {
    let mut members = Vec::with_capacity(placings.len());
    let mut waiting = vec![(placings, round, is_fixed)];
    while let Some((placings, round, is_fixed)) = waiting.pop() {
        for mut placing in placings {
            let stands = Round {
                corner: (
                    round.corner.0 + placing.place.0,
                    round.corner.1 + placing.place.1,
                ),
                moved: (
                    round.moved.0 + placing.moved.0,
                    round.moved.1 + placing.moved.1,
                ),
            };
            let is_fixed = is_fixed || placing.is_fixed;
            let layer = match placing.z {
                ZIndex::Layer(layer) => layer,
                ZIndex::Auto => {
                    let inner = std::mem::take(&mut placing.inner);
                    if !inner.is_empty() {
                        waiting.push((inner, stands, is_fixed));
                    }
                    0
                }
            };
            members.push(Member {
                layer,
                placing,
                stands,
                is_fixed,
            });
        }
    }
    crate::sort::by_key(&mut members, |member| (member.layer, member.placing.stamp));
    members
}
