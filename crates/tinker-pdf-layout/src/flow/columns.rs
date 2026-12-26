//! A multi-column container's content cut into its columns, `css-multicol-1`.
//!
//! Feature documentation: `docs/features/epub.md`.
//!
//! The content is laid out **once**, as wide as a column is, and is cut here as
//! [`crate::fragment`] cuts the document into pages: a column is a fragmentainer as well,
//! which ends where it is full and goes on at the top of the next one.
//!
//! **So does what a box in it holds past its own height** ([`Beyond`]). That is a flow beside
//! the container's, which *"does increase the length of the fragmented flow, spilling into or
//! generating additional fragmentainers as necessary"* (`css-break-3` §2.1): the columns are
//! as high and as many as the two of them take. In a set of columns there is nothing left of
//! it but what each of them has.
//!
//! **What no page has room for is in a set of its own**, whose one column is as high as it is:
//! the pages go through that ([`crate::fragment`]), and would go through what is beside it in
//! other columns, which is not read down the pages but down each column.

use std::collections::BTreeMap;

use tinker_pdf_css::property::{BorderStyle, Color, Sides};

use super::{
    beyond, translate, Abreast, Beyond, BlockRecord, Builder, Clip, Filling, FloatRecord, Item,
    ItemKind, MarginBreak, Name, Placing, Sublayout, EPSILON,
};
use crate::fragment::{room, room_after};
use crate::metrics::Metrics;
use crate::style::Consumed;
use crate::{BoxNode, Refusal};

/// A flow in a container's columns, and how much of it is in those that are filled.
#[derive(Clone, Copy)]
struct Open<'a> {
    /// The content past a box's height that it is, or nothing for the container's own.
    of: Option<&'a Beyond>,
    /// The boxes of the flow that this box is in.
    round: &'a [BlockRecord],
    items: &'a [Item],
    blocks: &'a [BlockRecord],
    /// Its first item that is not all in them, and how much of that is: only of
    /// [`ItemKind::Room`] is there ever any.
    next: usize,
    used: f64,
    /// How far down the container's own flow its top is.
    y: f64,
}

impl<'a> Open<'a> {
    /// All of the container's own.
    fn own(items: &'a [Item], blocks: &'a [BlockRecord]) -> Open<'a> {
        Open {
            of: None,
            round: &[],
            items,
            blocks,
            next: 0,
            used: 0.0,
            y: 0.0,
        }
    }

    /// How high the item is that it goes on with, where a page of this height has no room
    /// for it.
    fn high(&self, page: f64) -> Option<f64> {
        let next = self.items.get(self.next)?;
        let is_high = next.height > page + EPSILON && !matches!(next.kind, ItemKind::Room { .. });
        is_high.then_some(next.height)
    }
}

/// What one column has of one flow.
#[derive(Clone, Copy)]
struct Piece<'a> {
    /// The flow, whose first item here is [`Open::next`].
    flow: Open<'a>,
    /// One past the last of its items here, and how much of that one there is up to here
    /// if it goes on.
    to: usize,
    until: Option<f64>,
    /// Which column of its set it is in, and how far down that.
    column: usize,
    down: f64,
}

impl<'a> Piece<'a> {
    fn items(&self) -> &'a [Item] {
        self.flow.items.get(self.flow.next..self.to).unwrap_or(&[])
    }

    /// How far down its flow the first of its items is, or what there is of that here.
    fn top(&self) -> f64 {
        let first = self.items().first();
        first.map_or(0.0, |item| item.y + self.flow.used)
    }

    /// How far down the column it reaches.
    fn bottom(&self) -> f64 {
        let height = |item: &Item| self.until.unwrap_or(item.height);
        let last = self.items().last();
        self.down + last.map_or(0.0, |item| item.y + height(item) - self.top())
    }

    /// Its items for the column that they are in, in which what goes on beside the flow has
    /// pieces of its own.
    fn copies(&self) -> Vec<Item> {
        let kind = |item: &Item| match &item.kind {
            ItemKind::Beyond(_) => ItemKind::Edge,
            kind => kind.clone(),
        };
        let items = self.items().iter();
        let mut items: Vec<Item> = items
            .map(|item| Item {
                kind: kind(item),
                ..*item
            })
            .collect();
        if let (Some(until), Some(last)) = (self.until, items.last_mut()) {
            last.height = until;
        }
        if let Some(first) = items.first_mut() {
            first.y += self.flow.used;
            first.height -= self.flow.used;
        }
        items
    }
}

/// The columns that are side by side.
#[derive(Default)]
struct Set<'a> {
    /// What is in them: of each flow in the order of the columns, the container's own before
    /// what goes on beside it.
    pieces: Vec<Piece<'a>>,
    /// The flows that go on in the set after it.
    open: Vec<Open<'a>>,
}

impl Set<'_> {
    /// How high the highest of them is.
    fn height(&self) -> f64 {
        let bottoms = self.pieces.iter().map(Piece::bottom);
        bottoms.fold(0.0, f64::max)
    }

    /// How many of them there is something in.
    fn columns(&self) -> usize {
        let columns = self.pieces.iter().map(|piece| piece.column + 1);
        columns.max().unwrap_or(0)
    }
}

/// Fills at most `count` columns `height` high, greedily, with what is left of the flows in
/// `open`, which are cut into pages of the height `page` after that.
///
/// A column ends **before** the first item that would take it past the height,
/// which is `css-break-3`'s class-2 break — between line boxes — with a box's
/// own padding edge allowed as well, exactly as [`crate::fragment`]'s last tier
/// allows it. Room with nothing in it is filled to the end of the column, as it is to that
/// of a page, and the next one has the rest.
///
/// A column always takes at least one item of a flow that begins or goes on at its top,
/// however tall the item is. Without that clause a box taller than the target starts a new
/// column for ever, which is §9.3's own `"if the very first uncollected item wouldn't fit,
/// collect just it"` met in a different specification. One that no page has room for is
/// taken by a set that is as high as it is and has one column.
fn fill<'a>(open: &[Open<'a>], height: f64, count: usize, page: f64) -> Set<'a> {
    let mut set = Set::default();
    let mut flows: Vec<(Open<'a>, usize, f64)> = open.iter().map(|flow| (*flow, 0, 0.0)).collect();
    let mut at = 0;
    while let Some((mut flow, mut column, mut down)) = flows.get(at).copied() {
        at += 1;
        while let Some(first) = flow.items.get(flow.next).filter(|_| column < count) {
            if flow.high(page).is_some_and(|high| high > height + EPSILON) {
                break;
            }
            let top = first.y + flow.used;
            let bottom = top + (height - down);
            // How much of an item there is over the end of the column, if that cuts it.
            let cut = |at: usize| {
                let item: &Item = flow.items.get(at)?;
                let used = if at == flow.next { flow.used } else { 0.0 };
                let is_cut = matches!(item.kind, ItemKind::Room { .. })
                    && item.y + item.height > bottom + EPSILON;
                Some(bottom - item.y).filter(|until| is_cut && *until > used + EPSILON)
            };
            let is_past = |item: &Item| item.y + item.height > bottom + EPSILON;
            let least = flow.next + usize::from(down <= 0.0 && cut(flow.next).is_none());
            let rest = flow.items.get(least..).unwrap_or(&[]);
            let whole = least + rest.iter().position(is_past).unwrap_or(rest.len());
            let until = cut(whole);
            let piece = Piece {
                flow,
                to: whole + usize::from(until.is_some()),
                until,
                column,
                down,
            };
            for item in piece.items() {
                if let ItemKind::Beyond(beyond) = &item.kind {
                    let inner = Open {
                        of: Some(beyond),
                        round: flow.blocks,
                        items: &beyond.flow.items,
                        blocks: &beyond.flow.blocks,
                        next: 0,
                        used: 0.0,
                        y: flow.y + item.y,
                    };
                    flows.push((inner, column, down + item.y - top));
                }
            }
            if piece.to > flow.next {
                set.pieces.push(piece);
            }
            (flow.next, flow.used) = (whole, until.unwrap_or(0.0));
            (column, down) = (column + 1, 0.0);
        }
        if flow.next < flow.items.len() {
            set.open.push(flow);
        }
    }
    set
}

/// The columns of a whole container in sets of `count` under one another, and how high those
/// are together: the first set no higher than `first`, and each further one than `page`.
fn sets(
    own: Open<'_>,
    count: usize,
    filling: Filling,
    first: f64,
    page: f64,
) -> (Vec<Set<'_>>, f64) {
    let mut sets = Vec::new();
    let mut open = Vec::from([own]);
    let (mut total, mut held, mut room) = (0.0, 0.0, first);
    while !open.is_empty() {
        let height = filling.height(held).min(room);
        let high = open.iter().filter_map(|flow| flow.high(page));
        let high = high.fold(0.0, f64::max);
        let mut set = match high > height {
            true => fill(&open, high, 1, page),
            false => fill(&open, height, count, page),
        };
        if high <= height && set.open.is_empty() && matches!(filling, Filling::Balanced) {
            set = fill(&open, balance(&open, count, page).min(room), count, page);
        }
        total += set.height();
        open = std::mem::take(&mut set.open);
        sets.push(set);
        held += height;
        room = page;
    }
    (sets, total)
}

/// Whether a container can begin where there is `room` for its first set of columns:
/// each has something in it that fits, and the first is not one line of a paragraph
/// that has more of them to be together (§13.3.2's `orphans`).
fn begins(own: Open<'_>, count: usize, filling: Filling, room: f64, page: f64) -> bool {
    if own.high(page).is_some() {
        return false;
    }
    let set = fill(&[own], filling.height(0.0).min(room), count, page);
    let first = set.pieces.first().map_or(&[][..], Piece::items);
    let lines = first
        .iter()
        .filter(|item| matches!(item.kind, ItemKind::Line(_)));
    let lines = lines.count();
    let parted = match own.items.get(first.len()).map(|item| &item.kind) {
        Some(ItemKind::Line(line)) => {
            line.index_in_block == lines && lines > 0 && lines < usize::from(line.orphans)
        }
        _ => false,
    };
    !parted && set.height() <= room + EPSILON
}

/// `css-multicol-1` §7's `balance`: the shortest height that still fits what is
/// left of the flows in `open` in `count` columns.
///
/// **A search and not a division.** `total / count` is the answer only when the
/// content can be cut anywhere, and it cannot: the cuts are between items, so
/// the even share usually needs one more column than there is. The predicate
/// — *does this height fit in `count` columns* — is monotone in the height, so
/// a bisection finds the boundary.
///
/// Sixty-four halvings, which takes an interval of any real page height below
/// the last bit of an `f64`. The number is stated rather than tuned: the value
/// returned is only ever fed back through [`fill`], whose comparisons
/// carry `EPSILON`, so the last bits cannot reach the page.
///
/// Ruling 4: `floor` and halving are exact in IEEE-754 and identical on every
/// target, which is why the balance is arithmetic rather than a transcendental.
fn balance(open: &[Open<'_>], count: usize, page: f64) -> f64 {
    // In one column that has no end.
    let total = fill(open, f64::INFINITY, 1, page).height();
    if count <= 1 || total <= 0.0 {
        return total;
    }
    let mut lo = 0.0f64;
    let mut hi = total;
    for _ in 0..64 {
        let mid = lo + (hi - lo) / 2.0;
        if fill(open, mid, count, page).open.is_empty() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    // **The bisection's answer is a hair too small and the hair is visible.**
    // `fill` keeps a line whose bottom lands on the boundary to within
    // `EPSILON`, so the smallest height it *accepts* is a hair under the height
    // it then comes to -- and at that height the first column drops its last
    // line while the second still takes it. Seven lines into two columns split
    // three and four instead of four and three, which is a page that looks
    // deliberate.
    //
    // So the height is settled by asking the fill what it actually came to and
    // filling again at that. The second answer is a fixed point of the first,
    // and the loop is bounded rather than trusted.
    let mut height = hi;
    for _ in 0..4 {
        let actual = fill(open, height, count, page).height();
        if actual <= height + EPSILON {
            break;
        }
        height = actual;
    }
    height
}

/// What is in one piece of a flow and is none of its items.
#[derive(Default)]
struct Held {
    /// The boxes that they are in, each cut to them: a box that goes over the end of a
    /// column is a fragment in each that it is in, which is the page cutter's own rule met
    /// one level down.
    blocks: Vec<BlockRecord>,
    floats: Vec<FloatRecord>,
    placings: Vec<Placing>,
}

/// What is in each of the pieces of `sets`, in the order they are in there. The container's
/// own flow has `floats` in it, and what waits in any of them for its place is in
/// `placings`. Where the boxes that lines are in are asked for, `framed` says so.
fn hold(
    sets: &[Set<'_>],
    floats: Vec<FloatRecord>,
    placings: Vec<Placing>,
    framed: bool,
) -> Vec<Held> {
    // Of each flow, by the box whose content it is, the pieces with their places here.
    let mut flows: BTreeMap<Option<Name>, Vec<(usize, Piece<'_>)>> = BTreeMap::new();
    let pieces = sets.iter().flat_map(|set| &set.pieces);
    let mut held = Vec::new();
    for (at, piece) in pieces.enumerate() {
        let of = piece.flow.of.map(|beyond| beyond.name);
        flows.entry(of).or_default().push((at, *piece));
        held.push(Held::default());
    }
    let mut own = Some(floats);
    for pieces in flows.values() {
        let Some((_, Piece { flow, .. })) = pieces.first() else {
            continue;
        };
        let floats = match flow.of {
            None => own.take().unwrap_or_default(),
            Some(beyond) => beyond.flow.floats.clone(),
        };
        if let Some(beyond) = flow.of.filter(|_| framed) {
            // The box whose content it is, for what is in no other box in that.
            let order = |record: &BlockRecord| record.order;
            let stamp = beyond.name.stamp();
            let round = flow.round.binary_search_by_key(&Some(stamp), order);
            let round = round.ok().and_then(|at| flow.round.get(at));
            for (at, piece) in pieces {
                let blocks = held.get_mut(*at).map(|held| &mut held.blocks);
                if let (Some(blocks), Some(round)) = (blocks, round) {
                    blocks.push(BlockRecord {
                        first: Some(0),
                        last: piece.items().len(),
                        tail: 0,
                        painted: false,
                        replaced: None,
                        order: None,
                        clip: Clip::NONE,
                        ..round.clone()
                    });
                }
            }
        }
        for record in flow.blocks {
            let Some(first) = record.first else {
                continue;
            };
            let from = pieces.partition_point(|(_, piece)| piece.to <= first);
            for (at, piece) in pieces.get(from..).unwrap_or(&[]) {
                let lo = first.max(piece.flow.next);
                let hi = record.last.min(piece.to);
                if lo >= hi {
                    break;
                }
                if let Some(held) = held.get_mut(*at) {
                    let mut copy = record.clone();
                    copy.first = Some(lo - piece.flow.next);
                    copy.last = hi - piece.flow.next;
                    held.blocks.push(copy);
                }
            }
        }
        // A float inside a column stays inside it: its formatting context is
        // the container's own flow, so it belongs to the column its top fell
        // in and there is nothing for the page cutter to carry forward. The
        // same sentence a cell's float already carries. Decided once, here,
        // because each column belongs to exactly one set.
        //
        // **A clip's hidden tail belongs to the column of the item it
        // follows**, and not to the one its height falls in
        // ([`FloatRecord::follows`]). It is drawn after its column's items,
        // and it is the end of the text whose first lines that item ends, so
        // it reads in order only in that column or a later one. Its height is
        // the clip's padding edge, and a negative margin can put that above
        // the top of the kept line's own column.
        for float in floats {
            let is_over = |(_, piece): &(usize, Piece<'_>)| match float.follows {
                Some(after) => piece.flow.next < after,
                None => float.top + EPSILON >= piece.top(),
            };
            let column = pieces.iter().rposition(is_over).unwrap_or(0);
            let held = pieces.get(column).and_then(|(at, _)| held.get_mut(*at));
            if let Some(held) = held {
                held.floats.push(float);
            }
        }
    }
    // What is out of the flow is in the column that its place is in, and may reach out
    // of it: it is nobody's content.
    for mut placing in placings {
        let within = placing.within().map(Name::Past);
        let within = within.and_then(|of| flows.get(&Some(of)));
        if within.is_some() {
            placing.leave();
        }
        let Some(pieces) = within.or(flows.get(&None)) else {
            continue;
        };
        let is_under =
            |(_, piece): &(usize, Piece<'_>)| piece.flow.y + piece.top() <= placing.top() + EPSILON;
        let column = pieces.partition_point(is_under).saturating_sub(1);
        let held = pieces.get(column).and_then(|(at, _)| held.get_mut(*at));
        if let Some(held) = held {
            held.placings.push(placing);
        }
    }
    held
}

impl<M: Metrics> Builder<'_, M> {
    /// One column set: `node`'s children — or `run`, a run of them — laid out
    /// once at one column's width, sliced as `filling` has it and placed side
    /// by side. See [`Builder::columns`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn column_set(
        &mut self,
        node: &BoxNode,
        run: Option<&[BoxNode]>,
        style: &Consumed,
        content_x: f64,
        depth: usize,
        avoid: bool,
        (count, width, gap): (usize, f64, f64),
        filling: Filling,
    ) -> Result<(), Refusal> {
        let sub = self.subflow(node, Some(style), run, width, depth, avoid)?;
        if sub.items.is_empty() {
            self.adopt_alone(sub.placings, content_x);
            return Ok(());
        }
        let Sublayout {
            items: inner,
            blocks,
            floats,
            placings,
            ..
        } = sub;

        // §7: `balance` is the shortest height that still fits; `auto` fills
        // each column in turn, and a container with no stated height has no
        // bottom for the first column to reach — so all of it is the first
        // column.
        //
        // **And both are capped at the page.** [`crate::fragment`]'s slicer
        // cuts a band at one height across every column of it, which is right
        // for a table row and wrong for a column set: it puts the top of
        // column one and the top of column two on one page and the bottoms of
        // both on the next, so the book reads *across* the columns instead of
        // down them. The geometry it draws is right — that is what a
        // multi-column container looks like over two pages — and the reading
        // order is not, and a page's runs are sorted by a stamp that cannot
        // repair it.
        //
        // So the slicer is never handed a band it has to cut. A container that
        // goes on over pages becomes **several bands** stacked down the flow, one
        // column set each: the first no higher than what is left of the page that
        // the container begins on, the others than a page. That is what §8.1 and
        // `css-break-3` §5 make of a multi-column container across a
        // fragmentainer boundary.
        self.commit_margin();
        let page = self.page.1.max(EPSILON);
        let own = Open::own(&inner, &blocks);
        let (mut filled, height) = sets(own, count, filling, page, page);
        let mut kept = avoid && height <= page + EPSILON;
        if let Some(reached) = &mut self.reached {
            let here = room(&self.flow, self.y, page, reached);
            if height > here + EPSILON && here + EPSILON < page {
                let next = room_after(&self.flow, self.y, page, reached);
                kept &= height <= next + EPSILON;
                if !kept {
                    let first = match begins(own, count, filling, here, page) {
                        true => here,
                        false => next,
                    };
                    (filled, _) = sets(own, count, filling, first, page);
                }
            }
        }

        let mut held = hold(&filled, floats, placings, self.framed).into_iter();
        for (at, set) in filled.iter().enumerate() {
            if at > 0 {
                // A page may end between two sets, where nothing that is read is cut.
                let place = MarginBreak {
                    allowed_by_a: true,
                    allowed_by_b: !kept,
                    ..MarginBreak::default()
                };
                self.emit(0.0, ItemKind::Margin(place), true);
            }
            let mut band = Abreast {
                items: Vec::new(),
                blocks: Vec::new(),
            };
            let height = set.height();
            // The rules first, so a column's own backgrounds are drawn over
            // them rather than under. Their spacers are `Edge` items: nothing
            // to read, divisible by the page cutter, and the anchor a
            // `BlockRecord` needs for its height — the same device a table
            // row's spacer is. One fewer than the set has columns, because a
            // rule goes **between** two of them.
            let ruled = style.column_rule_width > 0.0 && style.column_rule_color.a != 0;
            let rules = if ruled {
                set.columns().saturating_sub(1)
            } else {
                0
            };
            for rule in 0..rules {
                let spacer = band.items.len();
                band.items.push(Item {
                    y: 0.0,
                    height,
                    kind: ItemKind::Edge,
                });
                // §5.1: *"the column rule is drawn in the middle of the gap"*,
                // so it is centred in the gap and not laid against either
                // column.
                let gap_left = content_x + (rule + 1) as f64 * width + rule as f64 * gap;
                band.blocks.push(BlockRecord {
                    x: gap_left + (gap - style.column_rule_width) / 2.0,
                    width: style.column_rule_width,
                    first: Some(spacer),
                    last: spacer + 1,
                    tail: 0,
                    background: style.column_rule_color,
                    border_width: Sides::all(0.0),
                    border_style: Sides::all(BorderStyle::None),
                    border_color: Sides::all(Color::TRANSPARENT),
                    painted: true,
                    replaced: None,
                    dy: 0.0,
                    // The rule belongs to the container: an `opacity` on it
                    // fades its rules with its text.
                    anchor: node.anchor,
                    order: None,
                    paint: None,
                    clip: Clip::NONE,
                });
            }
            let mut pieces: Vec<(&Piece<'_>, Held)> =
                set.pieces.iter().zip(held.by_ref()).collect();
            crate::sort::by_key(&mut pieces, |(piece, _)| piece.column);
            let mut pieces = pieces.into_iter().peekable();
            while let Some((first, _)) = pieces.peek() {
                let column = first.column;
                let dx = content_x + column as f64 * (width + gap);
                let (from, mut floats) = (band.blocks.len(), Vec::new());
                let mut flows = 0;
                while let Some((piece, held)) = pieces.next_if(|(next, _)| next.column == column) {
                    let base = band.items.len();
                    let dy = piece.down - piece.top();
                    let mut items = piece.copies();
                    let mut blocks = held.blocks;
                    for record in &mut blocks {
                        record.first = record.first.map(|first| first + base);
                        record.last += base;
                    }
                    translate(&mut items, &mut blocks, dx, dy);
                    band.items.append(&mut items);
                    band.blocks.append(&mut blocks);
                    self.adopt(held.placings, dx, self.y - piece.flow.y + dy);
                    floats.push((held.floats, dy));
                    flows += 1;
                }
                if flows > 1 {
                    // What a box holds is under the boxes after it wherever each is
                    // (CSS 2.2 Appendix E).
                    crate::sort::by_key(&mut band.blocks[from..], |record| record.order);
                }
                for (floats, dy) in floats {
                    let into = (&mut band.items, &mut band.blocks);
                    beyond::fold(floats, into, (dx, dy), f64::INFINITY);
                }
            }
            self.emit(height, ItemKind::Columns(Box::new(band)), true);
        }
        Ok(())
    }
}
