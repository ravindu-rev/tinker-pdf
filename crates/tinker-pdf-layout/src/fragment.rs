//! Fragmentation: one continuous column into pages, CSS 2.2 §13.3.
//!
//! # Where a break is *permitted* is not where a break is *preferred*
//!
//! An implementation written from the property list alone knows §13.3.1's
//! `page-break-before`, `page-break-after` and `page-break-inside` and
//! §13.3.2's `orphans` and `widows`, and will fill a page until it is full and
//! then cut. That answers *where should the break go*. §13.3.3 answers a
//! different question — *where may a break happen at all* — and a fragmenter
//! that only answers the first breaks inside things it must not.
//!
//! §13.3.3 gives two kinds of position and four rules:
//!
//! - **(1)** in the vertical margin between block-level boxes;
//! - **(2)** between line boxes inside a block container.
//!
//! - **Rule A** — a break at (1) is allowed only if the `page-break-after` and
//!   `page-break-before` of every element meeting at that margin allow it: at
//!   least one is `always`/`left`/`right`, or all of them are `auto`.
//! - **Rule B** — but if all of them are `auto` and a common ancestor has
//!   `page-break-inside: avoid`, it is not allowed.
//! - **Rule C** — a break at (2) is allowed only if at least `orphans` line
//!   boxes are left behind and at least `widows` are carried forward.
//! - **Rule D** — and only if `page-break-inside` is `auto`.
//!
//! **`orphans` and `widows` are two constraints that interact**, and rule C is
//! written as one sentence with an *and* in it for that reason. A fixture that
//! satisfies one can violate the other: a paragraph of three lines with
//! `orphans: 2` may be broken after its second line and not after its first,
//! and with `widows: 2` as well it may not be broken at all. The tests assert
//! each side on its own and then the pair, because a build that checked only
//! the orphan count passes every fixture that happens to be long enough.
//!
//! # The escape, which is the part an implementation omits
//!
//! §13.3.3 ends: *"if the above does not provide enough break points to keep
//! content from overflowing the page boxes, then rules B and D are dropped in
//! order to find additional breakpoints. If that still does not lead to
//! sufficient break points, rules A and C are dropped as well."* Without it, a
//! book with `page-break-inside: avoid` on `body` — which is a thing a real
//! stylesheet does — is one page as tall as the book, and every page after the
//! first is blank. With it, the break happens and [`Warning::BreakForcedPastTheRules`]
//! says where the rules had to be given up.

mod beside;
mod high;

use std::collections::BTreeMap;

use crate::flow::{
    tell, Again, BlockRecord, FloatRecord, Flow, Ground, InlineBox, Item, ItemKind, LineBox, Name,
    Repeats, Rows,
};
use crate::part::{Laid, Mark, Next, NotInParts, Part};
use crate::style::BoxPaint;
use crate::{
    AtomicFragment, BackgroundArea, BackgroundLayer, BoxFragment, Budget, ClipFragment,
    FrameFragment, FrameKind, Layout, Limits, Options, Page, Refusal, ReplacedFragment, TextRun,
    Warning,
};
use beside::Going;
pub(crate) use beside::Passed;
use high::{is_high, Held};
use tinker_pdf_css::property::{LengthPercentage, Sides};

/// Slack for a comparison against a page height, in points.
///
/// A line whose bottom lands on the page boundary to within a thousandth of a
/// point fits: the alternative is an accumulated rounding error pushing one
/// line onto a page of its own, which is a whole extra page in a book and is
/// not a decision anybody made.
const EPSILON: f64 = 1e-6;

/// Where a page ends and the next begins.
#[derive(Clone, Copy, Debug)]
struct Cut {
    /// One past the last item on this page.
    end: usize,
    /// The first item of the next page. Equal to `end` for a break between
    /// line boxes, and one more for a break **in** a margin — the margin is
    /// consumed by the break rather than appearing at the top of the next
    /// page, which is what stops a chapter opening a page one margin down.
    next: usize,
    /// Whether each of the rules allows it.
    by_rules: bool,
}

impl Cut {
    /// Between the item at this index and the one before it.
    fn at(index: usize) -> Cut {
        Cut {
            end: index,
            next: index,
            by_rules: true,
        }
    }
}

/// Which of §13.3.3's rules are still standing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// A, B, C and D.
    All,
    /// A and C: *"rules B and D are dropped"*.
    WithoutBd,
    /// None of them: *"rules A and C are dropped as well"*.
    WithoutAc,
}

/// How far the column has got on the page whose out-of-flow content is being
/// drawn: the two questions [`beside`] asks of it.
#[derive(Clone, Copy, Debug)]
struct Column {
    /// Where the next page's column begins. A float that begins at or below
    /// it is beside the next page's content and not this one's.
    reach: f64,
    /// How many of the column's items are on this page or an earlier one,
    /// counting a margin a break consumed. A clip's hidden tail that follows
    /// one of them is drawn here ([`crate::flow::FloatRecord::follows`]).
    done: usize,
}

impl Column {
    /// The column has run out: every float and every tail belongs here.
    const FINISHED: Column = Column {
        reach: f64::INFINITY,
        done: usize::MAX,
    };
}

/// Where a flow beside the column is on a page.
#[derive(Clone, Copy, Debug)]
struct On {
    /// How far down the column what is at the top of the page is there.
    top: f64,
    /// Where it goes on, if there is something of it on an earlier page: what stands over
    /// that is on that page.
    from: Option<f64>,
    column: Column,
}

/// How much of one float has been drawn, and what goes on beside it ([`Going`]).
#[derive(Clone, Debug, Default)]
struct Drawn<'a> {
    cursor: FloatCursor,
    going: Vec<Going<'a>>,
}

impl Drawn<'_> {
    /// None of any of so many.
    fn none_of(count: usize) -> Vec<Self> {
        let mut none = Vec::with_capacity(count);
        none.resize_with(count, Drawn::default);
        none
    }
}

/// How much of one float has been drawn.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloatCursor {
    /// One past the last of its items already on a page.
    next: usize,
    /// How much of the item after that is, which no page has room for.
    drawn: f64,
    /// Whether any of it has been drawn at all. A float that begins below this
    /// page is not started; one that began above it and is still going is.
    started: bool,
    /// Whether the page that it is beside had no room for all of it.
    held: bool,
}

impl FloatCursor {
    /// Whether the page that it is beside is done, with it or without room for it.
    fn is_met(&self) -> bool {
        self.started || self.held
    }

    /// Where the page begins that goes on with it, or `None` of the pages before that.
    fn slice(&self) -> Slice {
        match self.drawn > 0.0 {
            true => Slice {
                from: self.drawn,
                to: f64::INFINITY,
            },
            false => Slice::WHOLE,
        }
    }

    /// What of it is on the pages that are done, `offset` down one that has all of that.
    fn before(&self, offset: f64) -> Here {
        let cut = Slice {
            from: f64::NEG_INFINITY,
            to: self.drawn,
        };
        Here {
            cutting: Cutting {
                cut: Cutting::first(self.next, cut),
                ..Cutting::NONE
            },
            ..Here::all(self.next + usize::from(self.drawn > 0.0), offset)
        }
    }

    /// And the rest of it, of so many items.
    fn after(&self, all: usize) -> Here {
        Here {
            start: self.next,
            cutting: Cutting {
                cut: Cutting::first(self.next, self.slice()),
                ..Cutting::NONE
            },
            ..Here::all(all, 0.0)
        }
    }
}

/// The part of one band a page draws, in band-local coordinates.
///
/// A band is **one** flow item, so the page cutter's index cursor has no way to
/// say "half of it". This is the other half of that sentence, and it is the
/// idea [`FloatCursor`] already carries for a float: how much of one thing is
/// drawn, kept across pages. It is a coordinate and not an index because a
/// band's items are its cells' concatenated -- monotone within a cell and not
/// across the band -- so "one past the last drawn" has no single index to be.
#[derive(Clone, Copy, Debug)]
struct Slice {
    /// Band-local `y` above which everything is already on an earlier page.
    from: f64,
    /// And at or below which everything is on a later one.
    to: f64,
}

impl Slice {
    /// A band drawn whole, which is every band that fits a page.
    ///
    /// Unbounded on **both** sides rather than starting at zero, so a band
    /// whose first item sits above its own origin is drawn exactly as it was
    /// before there was a cut to express. A neutral value that quietly dropped
    /// such an item would be a slicer that lost content on the books it was
    /// not slicing.
    const WHOLE: Slice = Slice {
        from: f64::NEG_INFINITY,
        to: f64::INFINITY,
    };

    /// Whether an atomic item belongs to this slice, **by its top edge**.
    ///
    /// The top and not the middle or the bottom, because [`slice`] takes the
    /// cut where nothing atomic straddles it: every such item is wholly inside
    /// the slice its top is in. The one exception is an item taller than a
    /// whole page, which no cut avoids ([`high`]).
    fn holds(self, y: f64) -> bool {
        y + EPSILON >= self.from && y + EPSILON < self.to
    }

    /// The same of what is `y` down what it is of.
    fn under(self, y: f64) -> Slice {
        Slice {
            from: self.from - y,
            to: self.to - y,
        }
    }
}

/// What of a page a half-open **index** range cannot describe: the items of it that
/// are cut across pages, and what a table has on it again over the first item or
/// under the last.
#[derive(Clone, Copy, Debug)]
struct Cutting {
    /// The index into the flow of an item that began on an earlier page, or goes on on
    /// a later one, and the part of it this page draws.
    cut: [(usize, Slice); 2],
    /// A table's header over the page's first item.
    above: Option<Added>,
    /// A table's footer under its last.
    below: Option<Added>,
}

/// How much higher a table's box is on a page for the rows it has there again, and
/// with it each box that the table is in.
#[derive(Clone, Copy, Debug)]
struct Added {
    /// The table's record in the flow.
    table: usize,
    /// How many records after that are of its columns and column groups.
    columns: usize,
    /// [`Again::height`].
    height: f64,
    /// How much of that is from the far edge of the last of the rows on to the others,
    /// which is what a column is higher by.
    rows: f64,
}

impl Cutting {
    /// A page cut only between items, which is nearly all of them.
    const NONE: Cutting = Cutting {
        cut: [(usize::MAX, Slice::WHOLE); 2],
        above: None,
        below: None,
    };

    /// [`Cutting::cut`] where one item is cut and no other.
    fn first(index: usize, part: Slice) -> [(usize, Slice); 2] {
        let [_, none] = Cutting::NONE.cut;
        [(index, part), none]
    }

    /// What of the item at this index the page draws.
    fn of(self, index: usize) -> Slice {
        let cut = self.cut.iter().find(|(at, _)| *at == index);
        cut.map_or(Slice::WHOLE, |(_, part)| *part)
    }
}

/// What of a flow is on a page, and where.
#[derive(Clone, Copy, Debug)]
struct Here {
    /// Its first item there, and one past the last.
    start: usize,
    end: usize,
    /// How far down the page from its own place each of them is.
    offset: f64,
    /// How far down the column the place is that the flow's items are measured from,
    /// which is none for the column and for what is placed in it.
    place: f64,
    cutting: Cutting,
}

impl Here {
    /// All of so many items, from `offset` down the page.
    fn all(count: usize, offset: f64) -> Here {
        Here {
            start: 0,
            end: count,
            offset,
            place: 0.0,
            cutting: Cutting::NONE,
        }
    }

    /// How far down the column what is at the top of the page is.
    fn top(&self) -> f64 {
        self.place - self.offset
    }
}

/// A page as it is drawn, and what is met on the way.
struct Sheet<'a> {
    page: Page,
    /// How far down it there is room for what goes on beside the column, which has no end
    /// where the flow is not cut.
    height: f64,
    /// Whether it ends where a break is forced.
    paginate: bool,
    /// How far down the column what is at its top is, for the flow that is being drawn.
    top: f64,
    /// Where each flow beside the column is on it.
    beside: BTreeMap<Name, On>,
    /// The rows of a table in such a flow that are on it again, and how far down.
    again: Vec<(&'a Again, f64)>,
    warnings: Vec<(Warning, usize)>,
    /// What there is on it a second time for a page that ends in what it is of costs
    /// ([`cost`]).
    again_cost: usize,
    /// How much of each such flow is on the pages before this one, which has all that is
    /// before some place and is none of the document's ([`text_before`]).
    before: Option<&'a BTreeMap<Name, Passed>>,
    /// What it has of each box whose background image others paint their parts of, by its
    /// number and the first item that it has the part from ([`Ground`]).
    grounds: BTreeMap<(usize, usize), BackgroundArea>,
    /// Which item of the flow that a band is in the band is that is drawn.
    on: usize,
}

impl<'a> Sheet<'a> {
    /// An empty one, of a flow that `options` say how to cut.
    fn new(options: &Options) -> Sheet<'a> {
        Sheet {
            height: match options.paginate {
                true => options.height,
                false => f64::INFINITY,
            },
            paginate: options.paginate,
            ..Sheet::endless(blank(options))
        }
    }

    /// One that has room for all there is.
    fn endless(page: Page) -> Sheet<'a> {
        Sheet {
            page,
            height: f64::INFINITY,
            paginate: false,
            top: 0.0,
            beside: BTreeMap::new(),
            again: Vec::new(),
            warnings: Vec::new(),
            again_cost: 0,
            before: None,
            grounds: BTreeMap::new(),
            on: 0,
        }
    }

    /// Draws the rows that are on it again, and hands it out with its text in the order
    /// that it is read in.
    fn done(
        mut self,
        budget: &mut Budget,
        warnings: &mut Vec<(Warning, usize)>,
    ) -> Result<Page, Refusal> {
        budget.spend_layout(self.again_cost)?;
        for (rows, y) in std::mem::take(&mut self.again) {
            again(rows, y, budget, &mut self)?;
        }
        tell(warnings, &self.warnings);
        order(&mut self.page);
        Ok(self.page)
    }
}

/// Where one page ends, and what follows from it.
#[derive(Clone, Copy, Debug)]
struct Ending {
    /// One past the last item on the page.
    end: usize,
    /// [`Cutting::cut`].
    cut: [(usize, Slice); 2],
    /// How far down the column the page's last item reaches.
    bottom: f64,
    /// How far the column has got.
    column: Column,
    /// Where the next page begins: its first item, and how much of that is on this
    /// page or an earlier one.
    next: (usize, f64),
}

/// The table of [`Flow::repeats`] that the item at `index` is in, at the first of
/// the rows that are not its header's or further on.
fn table_at(flow: &Flow, index: usize) -> Option<&Repeats> {
    let after = flow
        .repeats
        .partition_point(|table| table.body.start <= index);
    let table = flow.repeats.get(after.checked_sub(1)?)?;
    (index < flow.blocks[table.table].last).then_some(table)
}

/// The room that a table's header or footer takes on a page that has it again.
fn height(rows: &Option<Again>) -> Option<f64> {
    rows.as_ref().map(|rows| rows.height)
}

/// What a fragment that a page has again costs the layout budget, whose unit is about a
/// table's slot; a run's text costs its length beside it.
const FRAGMENT: usize = 64;

/// What the fragments of `page` cost where they are drawn again, which no more input
/// is behind.
fn cost(page: &Page) -> usize {
    let fragments = page.runs.len()
        + page.boxes.len()
        + page.replaced.len()
        + page.clips.len()
        + page.atomics.len();
    let text: usize = page.runs.iter().map(|run| run.text.len()).sum();
    FRAGMENT.saturating_mul(fragments).saturating_add(text)
}

/// Draws a table's header or footer on a page that has it again, the room for it being
/// at `y`: as a page of its own, since nothing on it is the document's a second time.
fn again(rows: &Again, y: f64, budget: &mut Budget, out: &mut Sheet<'_>) -> Result<(), Refusal> {
    let mut copy = Sheet::endless(Page::default());
    // The columns that they are in are the page's.
    std::mem::swap(&mut copy.grounds, &mut out.grounds);
    let here = Here::all(rows.items.len(), y - rows.top);
    let group = std::slice::from_ref(&rows.group);
    draw(&rows.items, group, here, &mut copy);
    std::mem::swap(&mut copy.grounds, &mut out.grounds);
    let mut copy = copy.page;
    order(&mut copy);
    budget.spend_layout(cost(&copy))?;
    out.page.repeated.push(copy);
    Ok(())
}

/// Where the page ends in something that it goes through, down that: a band, or an item
/// that no page has room for. The page has it from `from` on and `available` room for it,
/// of the `page` that a whole one has.
///
/// `css-break-3` §3.1's class-3 break -- a break **inside** a box, which CSS
/// 2.2 §13.3.3 gives no position for at all. It is here because the
/// alternative is a band drawn over the bottom edge of the page.
///
/// **A line box is atomic and so are a picture and a nested band.** The cut is
/// taken at the top of the first thing that will not fit, so nothing that cannot
/// be halved is halved. A border edge and a row's own spacer *are* divided, because
/// a length can be and a box of text cannot -- and the decorations they anchor
/// are clipped to the cut by [`draw_held`]. What is higher than a page is gone
/// through where it begins the page ([`high`]).
///
/// **The `rowspan` constraint is honoured one level up and not here.** A band
/// is already the maximal run of grid rows a spanning cell joins, so any cut
/// inside one crosses a `rowspan` by construction. That is the reason a band
/// is cut only when it begins a page and overflows it anyway: an ordinary
/// table break goes between bands, where [`permitted`] puts it, and this
/// function is reached only when there is no page left to move the band to.
///
/// Returns the cut, and whether something that begins here has no room for all
/// of it though a whole page has.
fn slice((held, y): (Held<'_>, f64), from: f64, available: f64, page: f64) -> (f64, bool) {
    let limit = from + available;
    let mut cut = limit;
    let mut forced = false;
    high::each_whole(held, y, page, &mut |top, bottom| {
        if bottom <= limit + EPSILON {
            return;
        }
        if top <= from + EPSILON {
            // It begins where this page begins and does not end on it.
            forced |= !is_high(bottom - top, page);
            return;
        }
        cut = cut.min(top);
    });
    if cut <= from + EPSILON {
        // Every candidate cut is the top of the page, which is a page with
        // nothing on it and a loop with no end.
        forced = true;
        cut = limit;
    }
    (cut, forced)
}

/// One page of the column: where it begins and ends, and what it has again of a table.
struct Span<'a> {
    /// Where in the column the top of the page is.
    origin: f64,
    /// The table that goes on to it.
    onto: Option<&'a Repeats>,
    /// Whether that has neither its header nor its footer on it again, what its first
    /// row here holds being too high to stand beside them.
    alone: bool,
    header: Option<(&'a Repeats, &'a Again)>,
    footer: Option<(&'a Repeats, &'a Again)>,
    ending: Ending,
    /// The item that says so where something of the column is beyond it. None after the
    /// next was looked at to find where the page ends.
    stop: Option<usize>,
    /// Whether each rule allows for where it ends, and all that is on it has room there.
    by_rules: bool,
}

impl Span<'_> {
    /// What the page has of the flow that no range of its items says.
    fn cutting(&self) -> Cutting {
        let added = |(table, rows): (&Repeats, &Again), far: f64| Added {
            table: table.table,
            columns: table.columns,
            height: rows.height,
            rows: far,
        };
        let above = |(table, rows): (_, &Again)| added((table, rows), rows.height - rows.rows().0);
        let below = |(table, rows): (_, &Again)| added((table, rows), rows.rows().1);
        Cutting {
            cut: self.ending.cut,
            above: self.header.map(above),
            below: self.footer.map(below),
        }
    }

    /// Whether a table goes on to it without the header or the footer that it is to have on
    /// each page.
    fn is_without_its_rows(&self) -> bool {
        self.onto.is_some_and(|table| self.alone || table.refused)
    }
}

/// The page that begins with the item `cursor`, of which `drawn` is on an earlier one,
/// and has `room` for the flow, of the `fragmentainer` that a whole one has. The items
/// before `seen` are known to be on it.
///
/// `drawn` is zero whenever `cursor` names anything but a band, and zero again the
/// moment that moves, which is what keeps one `f64` enough for a whole book: only the
/// item the cutter is standing on can be half drawn.
fn span<'a>(
    flow: &'a Flow,
    (cursor, drawn): (usize, f64),
    seen: usize,
    (room, fragmentainer): (f64, f64),
    paginate: bool,
    warnings: &mut Vec<(Warning, usize)>,
) -> Span<'a> {
    let mut alone = false;
    loop {
        let top = flow.items[cursor].y + drawn;
        // `css-tables-3` §6.2: a table that goes on to this page has its header
        // over the first of its rows here, and the column begins under that.
        let onto = table_at(flow, cursor).filter(|table| cursor < table.end);
        let without = onto.map(|table| table.table).filter(|_| alone);
        let has_again = move |table: &&Repeats| Some(table.table) != without;
        let header = onto
            .filter(has_again)
            .and_then(|table| Some((table, table.header.as_ref()?)));
        let origin = top - header.map_or(0.0, |(_, rows)| rows.height);
        let limit = origin + room;
        let mut forced_at = None;
        let mut overflow_at = None;
        // The first margin beyond the page that is between a box's edge and what is in
        // it. It is nothing to end the page for: what comes after it says.
        let mut beyond = None;
        for index in seen.max(cursor)..flow.items.len() {
            // §13.3.1's forced break, which an unpaginated flow has nowhere
            // to take: RS §8.1 makes a pre-paginated document one page per
            // itemref, and a `page-break-before: always` inside one is a
            // declaration about a pagination that is not happening. The
            // infinite fragmentainer above cannot express this one -- a forced
            // break is a cut nothing overflowed into -- so it is the single
            // place the flag is read.
            if index > cursor && paginate && forces(flow, cursor, index) {
                forced_at = Some(index);
                break;
            }
            let item = &flow.items[index];
            let is_past = match &item.kind {
                ItemKind::Beyond(beyond) => {
                    index > cursor && !beside::has_room(beyond, limit - item.y, fragmentainer)
                }
                _ => item.y + item.height > limit + EPSILON,
            };
            if is_past {
                if let ItemKind::Margin(margin) = &flow.items[index].kind {
                    if index > cursor && !margin.is_place() {
                        beyond = beyond.or(Some(index));
                        continue;
                    }
                }
                overflow_at = Some(index);
                break;
            }
        }
        let stop = forced_at.or(overflow_at);
        // A page that ends among a table's rows has the table's footer under the
        // last of them, so it ends earlier where the two do not fit.
        if let Some(stop) = stop {
            let table = table_at(flow, stop).filter(has_again);
            if let Some((table, below)) =
                table.and_then(|table| Some((table, height(&table.footer)?)))
            {
                let past = |item: &Item| item.y + item.height > limit - below + EPSILON;
                let mut rows = table.body.start.max(cursor)..table.body.end.min(stop);
                if let Some(at) = rows.find(|index| past(&flow.items[*index])) {
                    forced_at = None;
                    overflow_at = Some(at);
                }
            }
        }

        // **Pushed, unless pushing it would not help.** This is the rule
        // [`beside`] already states for a float and it is `css-break-3` §4.3's:
        // a box that does not fit the space left goes whole to the next
        // fragmentainer, and a box that would not fit an empty one either is
        // broken where it stands rather than pushed for ever. For every other
        // item `choose` is the push, because the break it finds is before the
        // item. For a band it is this arm, because there is no break position
        // *inside* one for `choose` to find, and so it is for a line, a picture and an
        // edge that no page has room for: the page ends in the edge wherever it is, and
        // in the others where they are at its top, with nothing over them that is seen.
        //
        // Getting this wrong is a blank page, not a wrong one, which is why it
        // is worth the sentence: a band taller than a page that is pushed
        // anyway leaves the page it came from empty and then overflows the
        // next one.
        let is_band = |at: usize| {
            matches!(
                flow.items[at].kind,
                ItemKind::Rows(_) | ItemKind::FlexLine(_) | ItemKind::Columns(_)
            )
        };
        let overflowing = overflow_at.filter(|at| {
            let item = &flow.items[*at];
            let is_at_top = *at == cursor || (drawn == 0.0 && item.y <= top + EPSILON);
            match item.kind {
                ItemKind::Line(_) | ItemKind::Picture => {
                    is_at_top && is_high(item.height, fragmentainer)
                }
                ItemKind::Edge => {
                    (is_at_top || drawn == 0.0) && is_high(item.height, fragmentainer)
                }
                _ => is_band(*at),
            }
        });
        let mut by_rules = true;
        let mut ending = None;
        if let Some(at) = overflowing {
            // What a page has again beside a row of the table that this is one of.
            let table = table_at(flow, at)
                .filter(|table| at < table.body.end)
                .filter(has_again);
            let above = table.and_then(|table| height(&table.header)).unwrap_or(0.0);
            let below = table.and_then(|table| height(&table.footer)).unwrap_or(0.0);
            let from = if at == cursor { drawn } else { 0.0 };
            let available = limit - below - flow.items[at].y - from;
            let (end, forced) = slice(Held::of(&flow.items[at]), from, available, fragmentainer);
            // Cut it here if it begins this page -- there is nowhere left to
            // move it to -- or if a page of its own would not hold it either
            // and cutting it here costs no overflow. A cut that would overflow
            // is worse than a push, because the push gets a whole page to try
            // again with.
            let page = fragmentainer - above - below;
            let hopeless = flow.items[at].height - from > page + EPSILON;
            // A later band is cut here only on a page that did not begin
            // partway through a band: that page is told about one slice, so
            // the band it began inside would be drawn whole again.
            let is_here = at == cursor || (hopeless && !forced && drawn == 0.0);
            if available > EPSILON && (is_here || !is_band(at)) {
                if forced && above + below > 0.0 {
                    // The room the two take is what it needs, or some of it.
                    alone = true;
                    continue;
                }
                by_rules = !forced && is_band(at);
                if !is_band(at) && from == 0.0 {
                    // Where no rule has a page end.
                    warn(warnings, Warning::BreakForcedPastTheRules);
                }
                let bottom = flow.items[at].y + end;
                ending = Some(Ending {
                    end: at + 1,
                    // **The first slice is unbounded above**, for the reason
                    // [`Slice::WHOLE`] is: a negative margin can pull an item
                    // above the band's own top, and a first slice that began at
                    // zero held it on no page at all. Each later slice begins
                    // where the one before it ended, so every item is drawn
                    // exactly once.
                    cut: Cutting::first(
                        at,
                        Slice {
                            from: if from > 0.0 { from } else { f64::NEG_INFINITY },
                            to: end,
                        },
                    ),
                    bottom,
                    // The next page carries on inside this same band, so its
                    // column begins exactly where this slice ended, and every
                    // item before the band is done.
                    column: Column {
                        reach: bottom,
                        done: at,
                    },
                    next: (at, end),
                });
            }
        }
        // Room with nothing in it is filled to the end of the page, and the next one has
        // the rest: where it is not to be parted, only if it begins the page.
        let filled = overflow_at.filter(|at| match flow.items[*at].kind {
            ItemKind::Room { together } => !together || *at == cursor,
            _ => false,
        });
        if let Some(at) = filled {
            let from = if at == cursor { drawn } else { 0.0 };
            let end = limit - flow.items[at].y;
            if end > from + EPSILON {
                let begun = Slice {
                    from: drawn,
                    to: f64::INFINITY,
                };
                let ended = Slice {
                    from: if from > 0.0 { from } else { f64::NEG_INFINITY },
                    to: end,
                };
                ending = Some(Ending {
                    end: at + 1,
                    cut: match at > cursor && drawn > 0.0 {
                        true => [(cursor, begun), (at, ended)],
                        false => Cutting::first(at, ended),
                    },
                    bottom: limit,
                    column: Column {
                        reach: limit,
                        done: at,
                    },
                    next: (at, end),
                });
            }
        }
        let ending = match ending {
            Some(ending) => ending,
            None => {
                let cut = match (forced_at, overflow_at) {
                    (Some(at), _) => Cut {
                        end: at,
                        next: at + 1,
                        by_rules: true,
                    },
                    (None, None) => Cut {
                        end: flow.items.len(),
                        next: flow.items.len(),
                        by_rules: true,
                    },
                    (None, Some(at)) => choose(flow, cursor, at, warnings),
                };
                by_rules = cut.by_rules;
                let end = beyond.map_or(cut.end, |at| cut.end.min(at));
                let last = &flow.items[end - 1];
                Ending {
                    end,
                    // The band at `cursor`, if there is one being cut, finishes
                    // on this page: `drawn` is where its remainder starts and
                    // there is nothing below it left to clip.
                    cut: match drawn > 0.0 {
                        true => Cutting::first(
                            cursor,
                            Slice {
                                from: drawn,
                                to: f64::INFINITY,
                            },
                        ),
                        false => Cutting::NONE.cut,
                    },
                    bottom: last.y + last.height,
                    // Where the next page's column begins -- and **infinity on
                    // the last one**, because there is no next column for a float
                    // to belong to and a float below the last line still belongs
                    // to the book.
                    column: Column {
                        reach: flow
                            .items
                            .get(cut.next)
                            .map_or(f64::INFINITY, |item| item.y),
                        done: cut.next,
                    },
                    next: (cut.next, 0.0),
                }
            }
        };
        // The table whose rows go on to the next page, where it has a footer that
        // is not on this one.
        let footer = table_at(flow, ending.end - 1)
            .filter(|table| ending.end <= table.body.end)
            .filter(has_again)
            .and_then(|table| Some((table, table.footer.as_ref()?)));
        return Span {
            origin,
            onto,
            alone,
            header,
            footer,
            ending,
            stop,
            by_rules,
        };
    }
}

/// The page that the column has come to while it is made ([`room`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Reached {
    /// Its first item, and how much of that is on an earlier page.
    start: (usize, f64),
    /// One past the last item that is known to be on it.
    seen: usize,
    /// Where the pages before it begin that it was come to by.
    before: Vec<(usize, f64)>,
}

impl Reached {
    /// The page that begins at `start`, of which nothing else is known.
    pub(crate) fn at(start: (usize, f64)) -> Reached {
        Reached {
            start,
            seen: start.0,
            before: Vec::new(),
        }
    }

    /// Goes back to the page that the item before the one at `end` is on, where the column
    /// goes on after it by other items.
    pub(crate) fn go_back(&mut self, end: usize) {
        while self.start.0 >= end && self.start != (0, 0.0) {
            self.start = self.before.pop().unwrap_or_default();
        }
        self.seen = self.seen.min(end);
    }
}

/// How much is left at `y`, where the column has come to, of the page that is there,
/// each page being `height` high and the column cut into them as [`paginate`] will.
///
/// `reached` is moved on to that page, and what is known of it by then is not looked
/// for again.
pub(crate) fn room(flow: &Flow, y: f64, height: f64, reached: &mut Reached) -> f64 {
    // `paginate` says what there is to say of the pages.
    let mut unsaid = Vec::new();
    while reached.start.0 < flow.items.len() {
        let whole = (height, height);
        let page = span(flow, reached.start, reached.seen, whole, true, &mut unsaid);
        if page.stop.is_none() {
            reached.seen = flow.items.len();
            return page.origin + height - y;
        }
        reached.before.push(reached.start);
        reached.start = page.ending.next;
        reached.seen = page.ending.next.0;
    }
    height
}

/// How much of the page after `reached` there is for what is to come at `y`, where none
/// of it goes on that one: over it is what is not to be parted from it.
pub(crate) fn room_after(flow: &Flow, y: f64, height: f64, reached: &Reached) -> f64 {
    let cut = choose(flow, reached.start.0, flow.items.len(), &mut Vec::new());
    let top = flow.items.get(cut.next).map_or(y, |item| item.y);
    top + height - y
}

/// Where each page begins that [`paginate`] cuts the column into, for pages that are
/// `height` high.
pub(crate) fn tops(flow: &Flow, height: f64) -> Vec<f64> {
    // `paginate` says what there is to say of the pages.
    let mut unsaid = Vec::new();
    let mut tops = Vec::new();
    let mut start = (0usize, 0.0f64);
    while start.0 < flow.items.len() {
        let whole = (height, height);
        let page = span(flow, start, start.0, whole, true, &mut unsaid);
        tops.push(page.origin);
        if page.ending.next <= start {
            break;
        }
        start = page.ending.next;
    }
    tops
}

/// Cuts a flow into pages.
///
/// `budget` is charged for what a page has again of a table ([`again`]), and for the
/// `fixed` boxes on each page after the first.
pub(crate) fn paginate(
    flow: Flow,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
) -> Result<Layout, Refusal> {
    cut(&flow, options, limits, budget, None).map(|laid| laid.layout)
}

/// The same for the flow of one part of a table, whose pages go on from those that are
/// done and are as many as nothing that is to come can change.
pub(crate) fn part(
    flow: Flow,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
    part: &Part<'_>,
) -> Result<Laid, Refusal> {
    cut(&flow, options, limits, budget, Some(part))
}

fn cut(
    flow: &Flow,
    options: &Options,
    limits: &Limits,
    budget: &mut Budget,
    part: Option<&Part<'_>>,
) -> Result<Laid, Refusal> {
    // The fragmentainer, which is the page box for a paginated flow and has no
    // bottom at all for one that is not. **A local rather than a branch**: with
    // an infinite height every comparison below answers the way an unpaginated
    // flow needs it to -- nothing overflows, no cut is chosen, no band is
    // sliced, every float finishes on the page it began on -- so there is one
    // cutter and not two, and a rule added to it cannot be added to only one of
    // them. See [`Options::paginate`].
    let fragmentainer = if options.paginate {
        options.height
    } else {
        f64::INFINITY
    };
    let goes_on = part.is_some_and(|part| part.goes_on);
    let from = part.and_then(|part| part.from);
    // What is told of the rows of a part that goes on is told when they are done, and of
    // all that each part has in the last.
    let mut warnings = match goes_on {
        true => Vec::new(),
        false => flow.warnings.clone(),
    };
    let mut pages: Vec<Page> = Vec::new();
    // §9.6's out-of-flow boxes get cursors of their own rather than joining the
    // floats': they are drawn **after** every float, which is §9.9.1's painting
    // order, and they are never pushed.
    //
    let mut begun = Begun::of(flow, from);
    if flow.items.is_empty() && flow.floats.is_empty() && flow.positioned.is_empty() {
        // A book with nothing in it is one page rather than none, with what is on
        // every page: a caller that got zero pages would have to invent one, and
        // inventing one is where a page of the wrong size comes from.
        if !goes_on {
            let mut only = Sheet::endless(blank(options));
            fixed(flow, (&Copies::default(), 0), &mut only);
            pages.push(only.done(budget, &mut warnings)?);
        }
        let whole = 0..pages.len();
        return Ok(Laid {
            layout: Layout { pages, warnings },
            whole,
            mark: None,
        });
    }
    if from.is_some() {
        pages.push(text_before(flow, &begun));
    }
    let first = pages.len();

    // What is on every page, for its cost on each after the first.
    let mut everywhere = Sheet::endless(Page::default());
    fixed(flow, (&Copies::default(), 0), &mut everywhere);
    let copies = Copies::of(&everywhere.page, flow.paragraphs);
    let everywhere = cost(&everywhere.page);

    let rows = flow.rows.as_deref();
    let certain = match (goes_on, rows) {
        (true, rows) => rows.map_or(0, |rows| rows.certain),
        (false, _) => usize::MAX,
    };
    let mut reach = from.map_or(f64::NEG_INFINITY, |mark| mark.reach);
    let mut tops = from.map_or(Vec::new(), |mark| mark.tops.clone());
    let mut after = 0.0;
    while begun.start.0 < flow.items.len() {
        let mut said = Vec::new();
        let start = begun.start;
        let whole = (fragmentainer, fragmentainer);
        let span = span(flow, start, start.0, whole, options.paginate, &mut said);
        if goes_on && span.stop.is_none_or(|stop| stop + 1 >= certain) {
            break;
        }
        tell(&mut warnings, &said);
        after = span.origin + fragmentainer;
        let Span {
            origin,
            header,
            footer,
            ending,
            ..
        } = span;
        let mut built = Sheet::new(options);
        let here = Here {
            start: start.0,
            end: ending.end,
            offset: -origin,
            place: 0.0,
            cutting: span.cutting(),
        };
        emit(
            &flow.items,
            &flow.blocks,
            here,
            &mut begun.going,
            &mut built,
        );
        if let Some((_, rows)) = header {
            again(rows, 0.0, budget, &mut built)?;
        }
        if let Some((_, rows)) = footer {
            again(rows, ending.bottom - origin, budget, &mut built)?;
        }
        if span.is_without_its_rows() {
            warn(&mut warnings, Warning::TableHeaderNotRepeated);
        }
        if !pages.is_empty() {
            budget.spend_layout(everywhere)?;
        }
        let met = [&begun.floats, &begun.placed].map(|drawn| met(drawn));
        let on = (origin, ending.column);
        outside(flow, &mut begun, &mut built, on, (&copies, pages.len()));
        if let Some(rows) = rows {
            // What is not in the column is not on a page before the one that it is
            // written on, which may be done when it comes.
            for (records, drawn, before) in [
                (&flow.floats, &begun.floats, &met[0]),
                (&flow.positioned, &begun.placed, &met[1]),
            ] {
                let new = drawn.iter().zip(before).enumerate();
                let new = new.filter(|(_, (drawn, before))| drawn.cursor.is_met() && !**before);
                for (at, record) in new.filter_map(|(at, _)| Some((at, records.get(at)?))) {
                    let item = match record.stamp {
                        0 if at < rows.floats => 0,
                        0 => rows.after.1,
                        stamp => rows.item_of(stamp),
                    };
                    let top = record.items.first().map_or(f64::INFINITY, |item| item.y);
                    let on = record
                        .within
                        .and_then(|of| built.beside.get(&Name::Past(of)));
                    let reach = on.and_then(|on| on.from).unwrap_or(reach);
                    if item >= ending.end || top < reach - EPSILON {
                        let anchor = record.blocks.first().and_then(|block| block.anchor);
                        return Err(Refusal::NotInParts(NotInParts::Positioned(anchor)));
                    }
                }
            }
        }
        pages.push(built.done(budget, &mut warnings)?);
        if pages.len() > limits.max_pages {
            return Err(Refusal::TooManyPages { pages: pages.len() });
        }
        // A cut that made no progress would loop for ever. Neither `slice`
        // against a page with room on it nor `choose` returns one, and this is
        // the assertion that says so rather than the hope that says so.
        assert!(ending.next > start, "a page break made no progress");
        if flow.stands && rows.is_some_and(|rows| start.0 <= rows.body) {
            tops.push(origin);
        }
        reach = ending.column.reach;
        begun.start = ending.next;
    }
    if goes_on {
        return Ok(goes_on_from(
            flow, pages, first, warnings, begun, reach, tops, from,
        ));
    }

    // **A float can outlive the column it was written in**, and this is the
    // loop that stops that from losing it. Floats are taken out of flow, so a
    // figure at the foot of the last page of a chapter can extend past the last
    // line of it; the column has run out and the float has not. Without this,
    // the pages stop where the text does and the rest of the float is simply
    // never drawn — which is text conservation's own example of the defect it
    // exists for, and it renders beautifully.
    //
    // So can what a box holds past its height, which `css-break-3` §2.1 has
    // generate as many pages as it takes.
    let mut top = after;
    while begun.is_unfinished(flow) {
        let mut built = Sheet::new(options);
        if !pages.is_empty() {
            budget.spend_layout(everywhere)?;
        }
        if !begun.going.is_empty() {
            let end = flow.items.len();
            let here = Here {
                start: end,
                ..Here::all(end, -top)
            };
            emit(
                &flow.items,
                &flow.blocks,
                here,
                &mut begun.going,
                &mut built,
            );
        }
        // **Everything.** The column has run out, so there is no next one
        // for a float to belong to instead -- and holding one back here
        // would be a loop that never ends rather than a page that is
        // wrong: these pages exist only to finish the floats, and a float
        // that is never started never finishes.
        let on = (top, Column::FINISHED);
        outside(flow, &mut begun, &mut built, on, (&copies, pages.len()));
        pages.push(built.done(budget, &mut warnings)?);
        if pages.len() > limits.max_pages {
            return Err(Refusal::TooManyPages { pages: pages.len() });
        }
        top += fragmentainer;
    }

    let whole = first..pages.len();
    Ok(Laid {
        layout: Layout { pages, warnings },
        whole,
        mark: None,
    })
}

/// How far the pages have got that are done.
struct Begun<'a> {
    /// The first item that is not all on them, and how much of it is.
    start: (usize, f64),
    /// How much of each float is.
    floats: Vec<Drawn<'a>>,
    /// And of each positioned box.
    placed: Vec<Drawn<'a>>,
    /// What goes on beside the column.
    going: Vec<Going<'a>>,
}

impl<'a> Begun<'a> {
    /// Where the pages begin of a flow that goes on from the pages that `mark` is of.
    fn of(flow: &'a Flow, mark: Option<&Mark>) -> Begun<'a> {
        let Some(mark) = mark else {
            return Begun {
                start: (0, 0.0),
                floats: Drawn::none_of(flow.floats.len()),
                placed: Drawn::none_of(flow.positioned.len()),
                going: Vec::new(),
            };
        };
        let body = flow.rows.as_deref().map_or(0, |rows| rows.body);
        let start = match mark.next {
            Next::Before(item, drawn) => (item, drawn),
            Next::Rows(item, drawn) => (body + item, drawn),
        };
        let known: BTreeMap<(usize, usize), FloatCursor> = mark.placed.iter().copied().collect();
        let placed = names(&flow.positioned);
        let placed = placed.map(|name| known.get(&name).copied().unwrap_or_default());
        let placed: Vec<FloatCursor> = placed.collect();
        Begun {
            start,
            floats: beside::resume_floats(&flow.floats, &mark.floats, &mark.beside),
            placed: beside::resume_floats(&flow.positioned, &placed, &mark.beside),
            going: beside::resume(&flow.items, &mark.beside),
        }
    }

    /// Whether something that is not in the column has still something left to draw.
    fn is_unfinished(&self, flow: &Flow) -> bool {
        !self.going.is_empty()
            || unfinished(&self.floats, &flow.floats)
            || unfinished(&self.placed, &flow.positioned)
    }

    /// All that goes on beside the column, and beside what is not in it.
    fn all_going(&self) -> impl Iterator<Item = &Going<'a>> {
        let floats = self.floats.iter().chain(&self.placed);
        self.going
            .iter()
            .chain(floats.flat_map(|float| &float.going))
    }

    /// How far each of those has got.
    fn passed(&self) -> BTreeMap<Name, Passed> {
        let mut passed = BTreeMap::new();
        self.all_going().for_each(|going| going.note(&mut passed));
        passed
    }
}

/// What tells each positioned box from the others in every part of a table: its number in
/// the reading order, and which of the records with that it is.
fn names(records: &[FloatRecord]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut last = (0, 0);
    records.iter().map(move |record| {
        last = match record.stamp == last.0 {
            true => (last.0, last.1 + 1),
            false => (record.stamp, 0),
        };
        last
    })
}

/// Which of them a page has come to.
fn met(drawn: &[Drawn<'_>]) -> Vec<bool> {
    drawn.iter().map(|drawn| drawn.cursor.is_met()).collect()
}

/// The text of a flow that is on the pages which are done, on one page and where it is in the
/// column.
fn text_before(flow: &Flow, begun: &Begun<'_>) -> Page {
    let passed = begun.passed();
    let mut out = Sheet::endless(Page::default());
    out.before = Some(&passed);
    let (at, drawn) = begun.start;
    let cut = Slice {
        from: f64::NEG_INFINITY,
        to: drawn,
    };
    let cutting = Cutting {
        cut: Cutting::first(at, cut),
        ..Cutting::NONE
    };
    let here = Here {
        cutting,
        ..Here::all(at + usize::from(drawn > 0.0), 0.0)
    };
    draw(&flow.items, &flow.blocks, here, &mut out);
    for (records, drawn) in [
        (&flow.floats, &begun.floats),
        (&flow.positioned, &begun.placed),
    ] {
        for (record, drawn) in records.iter().zip(drawn) {
            let here = drawn.cursor.before(0.0);
            draw(&record.items, &record.blocks, here, &mut out);
        }
    }
    text_of(out.page)
}

/// The text that is on the pages from the one that begins at `begun` on.
fn text_after<'a>(flow: &'a Flow, begun: &Begun<'a>) -> Page {
    let mut out = Sheet::endless(Page::default());
    let (at, drawn) = begun.start;
    let cut = Slice {
        from: match drawn > 0.0 {
            true => drawn,
            false => f64::NEG_INFINITY,
        },
        to: f64::INFINITY,
    };
    let here = Here {
        start: at,
        cutting: Cutting {
            cut: Cutting::first(at, cut),
            ..Cutting::NONE
        },
        ..Here::all(flow.items.len(), 0.0)
    };
    let mut going = begun.going.clone();
    draw_with(&flow.items, &flow.blocks, here, &mut going, &mut out);
    for (records, drawn) in [
        (&flow.floats, &begun.floats),
        (&flow.positioned, &begun.placed),
    ] {
        for (record, drawn) in records.iter().zip(drawn) {
            let here = drawn.cursor.after(record.items.len());
            let mut going = drawn.going.clone();
            draw_with(&record.items, &record.blocks, here, &mut going, &mut out);
        }
    }
    text_of(out.page)
}

/// A page of nothing but the text of `page`, its pictures, the boxes that stand in it and
/// what the boxes round them clip.
fn text_of(page: Page) -> Page {
    let mut text = Page {
        runs: page.runs,
        replaced: page.replaced,
        atomics: page.atomics,
        clips: page.clips,
        ..Page::default()
    };
    order(&mut text);
    text
}

/// What a part of a table that goes on comes to: its `pages`, of which those from `first`
/// on are done, and where the next one goes on. It keeps every row that something is not
/// done of, and from the last band over them on that there is something in, whose borders
/// are theirs too.
#[allow(clippy::too_many_arguments)]
fn goes_on_from(
    flow: &Flow,
    mut pages: Vec<Page>,
    first: usize,
    mut warnings: Vec<(Warning, usize)>,
    begun: Begun<'_>,
    reach: f64,
    tops: Vec<f64>,
    from: Option<&Mark>,
) -> Laid {
    let rows = flow.rows.as_deref();
    let (at, drawn) = begun.start;
    // A box that is on every page may stand where a page has it that is not found yet.
    let stands = |rows: &Rows| flow.stands && at <= rows.body;
    let Some(rows) = rows.filter(|rows| pages.len() > first && !stands(rows)) else {
        return Laid {
            layout: Layout::default(),
            whole: 0..0,
            mark: from.cloned(),
        };
    };
    let mut unfinished = at.saturating_sub(rows.body) / 2;
    let mut goes_on = |stamp: usize| {
        let band = rows.band_of(stamp);
        unfinished = band.map_or(unfinished, |band| unfinished.min(band));
    };
    for (record, drawn) in flow.positioned.iter().zip(&begun.placed) {
        if drawn.cursor.next < record.items.len() {
            goes_on(record.stamp);
        }
    }
    begun.all_going().for_each(|going| going.each(&mut goes_on));
    let mut over = rows.bands.iter().take(unfinished);
    let keep = over.rposition(|band| band.solid).unwrap_or(0);
    let mut clamped = from.is_some_and(|mark| mark.clamped);
    for band in &rows.bands[..keep] {
        tell(&mut warnings, &band.warnings);
        if band.clamped && !clamped {
            clamped = true;
            warn(&mut warnings, Warning::RowspanPastTheRowGroup);
        }
    }
    // The band after the last that is certain is where it is whatever comes after it.
    let last = rows.certain.saturating_sub(rows.body) / 2;
    let bands = rows.bands.get(keep..=last).unwrap_or_default().to_vec();
    let placed = names(&flow.positioned).zip(begun.placed.iter().map(|drawn| drawn.cursor));
    let placed = placed.filter(|(_, cursor)| cursor.is_met()).collect();
    let whole = first..pages.len();
    pages.push(text_after(flow, &begun));
    let mark = Mark {
        row: rows.bands[keep].row,
        columns: rows.columns.clone(),
        borders: rows.borders.clone(),
        under: rows.under,
        bands,
        clamped,
        next: match at >= rows.body {
            true => Next::Rows(at - rows.body - 2 * keep, drawn),
            false => Next::Before(at, drawn),
        },
        reach,
        floats: begun.floats.iter().map(|drawn| drawn.cursor).collect(),
        placed,
        beside: begun.passed(),
        tops,
    };
    Laid {
        layout: Layout { pages, warnings },
        whole,
        mark: Some(mark),
    }
}

/// Sorts a page's runs into document order.
///
/// **Stable**, and that is load-bearing twice: a list marker shares its line's
/// first stamp and has to stay in front of it, and two runs of one line share
/// nothing but their order in the line.
fn order(page: &mut Page) {
    crate::sort::by_key(&mut page.runs, |run| run.order);
}

/// Whether any of these records still has something left to draw, or what goes on beside
/// one has.
fn unfinished(drawn: &[Drawn<'_>], records: &[FloatRecord]) -> bool {
    let mut each = drawn.iter().zip(records);
    each.any(|(drawn, record)| drawn.cursor.next < record.items.len() || !drawn.going.is_empty())
}

/// Everything on a page that is not in the column, in CSS 2.2 §9.9.1's order.
///
/// Floats first, then the absolutely positioned boxes, then the `fixed` ones —
/// §9.9.1's layers 5, 8 and 8 again, with `fixed` last because §9.6.1 makes it
/// the one thing that is on every page and therefore over everything on each of
/// them. The reading-order stamp still decides where its **text** goes: `order`
/// sorts the runs afterwards, so a running header printed on every page reads
/// where the document wrote it and not where the page drew it.
///
/// What floats in what goes on beside the column is among the floats, and `on` says how
/// far down the column the top of the page is and how far that has come.
fn outside<'a>(
    flow: &'a Flow,
    begun: &mut Begun<'a>,
    out: &mut Sheet<'a>,
    on: (f64, Column),
    copies: (&Copies, usize),
) {
    let (top, column) = on;
    beside(&flow.floats, &mut begun.floats, out, top, column);
    for going in &mut begun.going {
        going.draw_floats(out);
    }
    begun.going.retain_mut(Going::is_going);
    beside(&flow.positioned, &mut begun.placed, out, top, column);
    fixed(flow, copies, out);
}

/// The bidi paragraphs of the `fixed` boxes, for the numbers that they have on each
/// page ([`TextRun::paragraph`]).
#[derive(Default)]
struct Copies {
    /// Their numbers as they were set, in ascending order.
    own: Vec<usize>,
    /// How many paragraphs were set in all.
    all: usize,
}

impl Copies {
    /// Of a page with nothing but the `fixed` boxes on it.
    fn of(page: &Page, all: usize) -> Copies {
        let mut own: Vec<usize> = page.runs.iter().map(|run| run.paragraph).collect();
        own.extend(page.atomics.iter().map(|atomic| atomic.unit.paragraph));
        crate::sort::by_key(&mut own, |number| *number);
        own.dedup();
        own.retain(|number| *number != 0);
        Copies { own, all }
    }

    /// The number that such a paragraph has on the page with this index: its own on the
    /// first one, and one that no other has on each after it.
    ///
    /// What is on every page is charged to the budget for each, so there are far fewer
    /// of these than there are numbers.
    fn number(&self, paragraph: usize, page: usize) -> usize {
        match (page.checked_sub(1), self.own.binary_search(&paragraph)) {
            (Some(before), Ok(at)) => self.all + before * self.own.len() + at + 1,
            _ => paragraph,
        }
    }
}

/// **§9.6.1's paged answer, in one loop.** *"In the case of paged media, fixed
/// boxes are repeated on every page, and are fixed with respect to the page box."*
/// Their own cursors are not kept, because a box that is drawn whole on every page
/// has nothing to carry forward.
///
/// **What is in one is a paragraph again on each page**, `page` being its index: a
/// caller resolves a paragraph over the text of all its runs, wherever they are, and one
/// that a page break cut goes on from one page to the next. Two copies of a line do not.
fn fixed<'a>(flow: &'a Flow, (copies, page): (&Copies, usize), out: &mut Sheet<'a>) {
    let (runs, atomics) = (out.page.runs.len(), out.page.atomics.len());
    // Whole on each, with no other for the rest of one.
    let height = std::mem::replace(&mut out.height, f64::INFINITY);
    let paginate = std::mem::replace(&mut out.paginate, false);
    for record in &flow.fixed {
        let here = Here::all(record.items.len(), 0.0);
        draw(&record.items, &record.blocks, here, out);
    }
    (out.height, out.paginate) = (height, paginate);
    let units = out.page.atomics.iter_mut().skip(atomics);
    let units = units.map(|atomic| &mut atomic.unit);
    for run in out.page.runs.iter_mut().skip(runs).chain(units) {
        run.paragraph = copies.number(run.paragraph, page);
    }
}

/// Draws whatever of each float belongs on this page.
///
/// A float is placed in the column's coordinates and drawn in the page's, and
/// the two agree exactly until a float does not fit the page it started on.
/// Then it is **broken**: what fits is drawn here and the rest starts at the
/// top of the next page. `css-break-3` would push the whole box instead, which
/// is a different layout of the text beside it and not a different position for
/// the box — see [`Warning::FloatBrokenAcrossPages`].
///
/// What a box in one holds past its height goes on beside it ([`Going`]), and over the
/// pages after its last where it takes them.
fn beside<'a>(
    records: &'a [FloatRecord],
    drawn: &mut [Drawn<'a>],
    out: &mut Sheet<'a>,
    top: f64,
    column: Column,
) {
    let height = out.height;
    for (float, drawn) in records.iter().zip(drawn.iter_mut()) {
        let Drawn { cursor, going } = drawn;
        let all = float.items.len();
        if cursor.next >= all {
            if !going.is_empty() {
                let here = Here {
                    start: all,
                    ..Here::all(all, -top)
                };
                draw_with(&float.items, &float.blocks, here, going, out);
                going.retain_mut(Going::is_going);
            }
            continue;
        }
        // One that stands in what goes on beside the column goes by that. Where a page has
        // none of that any more, there is nothing after it on any.
        let on = float.within.and_then(|of| out.beside.get(&Name::Past(of)));
        let (top, column) = match (on, float.within) {
            (Some(on), _) => (on.top, on.column),
            (None, Some(_)) if column.done < usize::MAX => continue,
            (None, _) => (top, column),
        };
        // **A clip's hidden tail is drawn whole, on the page that holds the
        // item it follows**: it is the rest of the text whose first lines
        // that item ends, under the same reading-order stamp, so this page or
        // a later one is the only place it reads in order. Not by its height,
        // which says the same thing only while the column's `y` grows with
        // its index, and a negative margin moves it back up. Never broken: it
        // has no height to break, and breaking it spent a page an item.
        if let Some(after) = float.follows {
            if after <= column.done {
                let here = Here {
                    start: cursor.next,
                    ..Here::all(all, -top)
                };
                draw_with(&float.items, &float.blocks, here, going, out);
                cursor.next = all;
                cursor.started = true;
            }
            continue;
        }
        let reach = column.reach;
        let start = cursor.next;
        if !cursor.started {
            // **A page's floats are the ones beside the column it holds**, and
            // that is not the same as the ones within a page height of its top.
            // The two agree until a page ends early -- which is what a forced
            // break does, and what `page-break-before: always` on a chapter
            // heading does on nearly every page of a real book. Then
            // `top + height` reaches past the break into the next page's
            // column and draws a float that belongs over there: before the
            // heading it was written after, on the page before its own.
            //
            // `reach` is where the next page's column begins, so this asks the
            // question §9.5 asks -- is this float beside *this* content -- and
            // not the one the page box happens to answer.
            if float.items[start].y >= reach - EPSILON {
                // It begins on a page that has not been reached yet.
                continue;
            }
            // **A float that has not begun is pushed rather than broken**, and
            // that is `css-break-3`'s rule rather than a convenience: a figure
            // that would fit on a page of its own belongs whole on the next
            // one. It costs nothing here because nothing of it has been drawn
            // yet — which is exactly why the same cannot be done once it has,
            // and why a float taller than a whole page is broken wherever it
            // starts rather than pushed for ever.
            //
            // **The margin box decides, not the first item.** Asking whether
            // the first item fits is asking about a zero-height margin, which
            // always fits: the push never ran, the break path did its work
            // instead, and the fixture named for the push passed. The
            // injection campaign is what said so — see the plan's milestone 10
            // note.
            // **And an absolutely positioned box is never pushed.** The
            // push moves a box to the next page, which is the one thing
            // `position: absolute` forbids: where the box is is the whole of
            // what the declaration said. So a positioned box that does not fit
            // is broken exactly where a float taller than a page is.
            let fits = float.bottom <= top + height + EPSILON;
            if float.pushable && !fits && float.bottom - float.top <= height + EPSILON {
                cursor.held = true;
                continue;
            }
            cursor.started = true;
        }
        // A float continuing onto this page, or held back from the one before,
        // starts at the top of it, and everything after it keeps the spacing the
        // column gave it. The page may begin further up the column than what goes
        // on here, where the one before ended sooner than the float did. One that
        // is above the top of the first page is there by its own offset or its own
        // margin, and stays there.
        let drawn = cursor.drawn;
        let shift = match start > 0 || drawn > 0.0 || cursor.held {
            true => top - float.items[start].y - drawn,
            false => 0.0,
        };
        let offset = shift - top;
        let mut cut = (start, cursor.slice());
        cursor.drawn = 0.0;
        while let Some(item) = float.items.get(cursor.next) {
            let y = item.y + offset;
            if y + item.height > height + EPSILON {
                // The page ends in what no page has room for, where nothing that is seen is
                // over it here, and the next one goes on with it.
                let from = if cursor.next == start { drawn } else { 0.0 };
                let is_at_top = item.y + from <= float.items[start].y + drawn + EPSILON;
                let room = height - y - from;
                if is_at_top && is_high(item.height, height) && room > EPSILON {
                    let (to, _) = slice(Held::of(item), from, room, height);
                    cut = (
                        cursor.next,
                        Slice {
                            from: if from > 0.0 { from } else { f64::NEG_INFINITY },
                            to,
                        },
                    );
                    cursor.drawn = to;
                }
                if cursor.next > start || cursor.drawn > 0.0 {
                    warn(&mut out.warnings, Warning::FloatBrokenAcrossPages);
                    break;
                }
            }
            cursor.next += 1;
        }
        let here = Here {
            start,
            cutting: Cutting {
                cut: Cutting::first(cut.0, cut.1),
                ..Cutting::NONE
            },
            ..Here::all(cursor.next + usize::from(cursor.drawn > 0.0), offset)
        };
        draw_with(&float.items, &float.blocks, here, going, out);
        going.retain_mut(Going::is_going);
    }
}

/// Whether the page that begins with the item `start` has to end at the item `index`.
///
/// What the boxes over clearance and the one that has it force is forced under it
/// ([`crate::flow::MarginBreak::cleared`]): the page after begins with that box, and not
/// with room for floats that are on the page before. Where they go on, and a page ends
/// over the clearance to begin with it, that end is the one they force.
fn forces(flow: &Flow, start: usize, index: usize) -> bool {
    let margin = |at: usize| match flow.items.get(at).map(|item| &item.kind) {
        Some(ItemKind::Margin(margin)) => Some(margin),
        _ => None,
    };
    let over = index.checked_sub(2).and_then(margin);
    let is_done = over.is_some_and(|over| over.cleared) && start + 1 == index;
    margin(index).is_some_and(|margin| margin.forced && !margin.cleared && !is_done)
}

/// The best permitted cut at or before `overflow`, relaxing §13.3.3's rules in
/// the order §13.3.3 relaxes them.
fn choose(
    flow: &Flow,
    cursor: usize,
    overflow: usize,
    warnings: &mut Vec<(Warning, usize)>,
) -> Cut {
    for tier in [Tier::All, Tier::WithoutBd, Tier::WithoutAc] {
        let mut best: Option<Cut> = None;
        for index in (cursor + 1)..=overflow {
            if let Some(cut) = permitted(flow, index, tier) {
                best = Some(Cut {
                    by_rules: tier == Tier::All,
                    ..cut
                });
            }
        }
        if let Some(cut) = best {
            if tier == Tier::WithoutAc {
                warn(warnings, Warning::BreakForcedPastTheRules);
            }
            return cut;
        }
    }
    // Nothing at all is permitted, which happens when the overflowing item is
    // the first on the page — a line box taller than the page, or a border and
    // padding that fill it. The content is emitted anyway: overflowing a page
    // loses nothing, and dropping the item would lose a line of the book.
    warn(warnings, Warning::BreakForcedPastTheRules);
    Cut {
        end: (overflow).max(cursor + 1),
        next: (overflow).max(cursor + 1),
        by_rules: false,
    }
}

/// Whether a break at this item is permitted under a tier's rules. One past the last is
/// a band that is still to come ([`room_after`]).
fn permitted(flow: &Flow, index: usize, tier: Tier) -> Option<Cut> {
    let Some(item) = flow.items.get(index) else {
        return (tier == Tier::WithoutAc).then_some(Cut::at(index));
    };
    match &item.kind {
        ItemKind::Margin(margin) => {
            let ok = match tier {
                Tier::All => margin.allowed_by_a && margin.allowed_by_b,
                Tier::WithoutBd => margin.allowed_by_a,
                Tier::WithoutAc => true,
            };
            // The spacing under a table's last row and the margin after it are
            // one place, and a break there takes both.
            let after = flow.items.get(index + 1).map(|item| &item.kind);
            let both = margin.ends_rows && matches!(after, Some(ItemKind::Margin(_)));
            ok.then_some(Cut {
                next: index + 1 + usize::from(both),
                ..Cut::at(index)
            })
        }
        ItemKind::Line(line) => {
            let before = line.index_in_block;
            let after = line.lines_in_block.saturating_sub(before);
            let rule_c = before >= usize::from(line.orphans) && after >= usize::from(line.widows);
            let rule_d = !line.avoid_inside;
            let ok = match tier {
                Tier::All => rule_c && rule_d,
                Tier::WithoutBd => rule_c,
                Tier::WithoutAc => true,
            };
            ok.then_some(Cut::at(index))
        }
        // `css-break-3` §4.1's class C: the gap between what is in a box and the edge of its
        // content, which rule 4 there has go by the same as rule B here.
        ItemKind::Room { together } => (tier != Tier::All || !together).then_some(Cut::at(index)),
        // §13.3.3 gives no break position between a block container's content
        // edge and its child content — that is `css-break-3`'s addition and
        // not CSS 2.2's — so a border or a padding is not a break position
        // until every rule has been dropped. A band of table rows is the same
        // answer for a different reason: **a break inside it would cut a cell
        // in half across a `rowspan`**, and §13.3.3 gives no position there
        // either. A table breaks between its bands, which are the `Margin`
        // items §17.6.1's vertical spacing emits.
        //
        // **This is still the answer now that a band can be cut**, and it is
        // what honours the `rowspan`: a band is the maximal run of grid rows a
        // spanning cell joins, so no cut inside one can avoid crossing one.
        // `slice` is reached only when the band begins a page and overflows it
        // anyway -- when the choice is a crossed `rowspan` or a page drawn
        // over its own bottom edge -- and never when moving the band whole to
        // the next page would do.
        //
        // What goes on beside the column is broken from what is before it in its
        // box where that may be, and the column goes on without it then
        // ([`beside::has_room`]): so where it is the item that a page ends before,
        // that is none of these places either.
        ItemKind::Edge
        | ItemKind::Picture
        | ItemKind::Rows(_)
        | ItemKind::FlexLine(_)
        | ItemKind::Columns(_)
        | ItemKind::Beyond(_) => (tier == Tier::WithoutAc).then_some(Cut::at(index)),
    }
}

/// A page with nothing on it, which has a list of its frames where `options`
/// ask for one: every function that draws on a page adds to it then.
fn blank(options: &Options) -> Page {
    Page {
        frames: options.framed.then(Vec::new),
        ..Page::default()
    }
}

/// The box a line is in, for the line's frame.
#[derive(Clone, Copy, Debug, Default)]
struct Within {
    /// The [`BlockRecord::anchor`] of the innermost box with one.
    anchor: Option<u32>,
    /// The left edge of the innermost box.
    x: f64,
    /// How far its ink is from its place ([`BlockRecord::dy`]).
    dy: f64,
}

/// The innermost of `blocks` that each of the items from `start` to `end` is
/// in, or `outer`, the box they are all in; nothing for a page that says
/// nothing of its frames.
fn within(
    blocks: &[BlockRecord],
    (start, end): (usize, usize),
    outer: Within,
    out: &Page,
) -> Vec<Within> {
    if out.frames.is_none() {
        return Vec::new();
    }
    let mut inside = vec![outer; end.saturating_sub(start)];
    // In tree order, so a box comes after every box that it is in.
    for block in blocks {
        let Some(head) = block.first else {
            continue;
        };
        let from = head.max(start) - start;
        let to = (block.last + block.tail).min(end).saturating_sub(start);
        for slot in inside.get_mut(from..to).unwrap_or_default() {
            *slot = Within {
                anchor: block.anchor.or(slot.anchor),
                x: block.x,
                dy: block.dy,
            };
        }
    }
    inside
}

/// Lists a line box whose top is at `y` on the page, as far across as what is on
/// it reaches, and what a formula set on it paints.
fn frame_line(line: &LineBox, (y, height): (f64, f64), within: Within, out: &mut Page) {
    let Some(frames) = out.frames.as_mut().filter(|_| !line.hidden) else {
        return;
    };
    let y = y + within.dy;
    let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut reach = |x: f64, width: f64| {
        from = from.min(x).min(x + width);
        to = to.max(x).max(x + width);
    };
    for run in &line.runs {
        reach(run.x, run.width);
    }
    match &line.math {
        Some(formula) => {
            reach(formula.right, 0.0);
            let baseline = y - within.dy + line.baseline;
            for decoration in &formula.decorations {
                reach(decoration.x, decoration.width);
                frames.push(FrameFragment {
                    x: decoration.x,
                    y: decoration.y + baseline,
                    width: decoration.width,
                    height: decoration.height,
                    anchor: decoration.anchor,
                    kind: FrameKind::Drawing,
                });
            }
        }
        None => {
            for placed in &line.boxes {
                reach(placed.unit.x, placed.unit.width);
            }
        }
    }
    let (x, width) = match from <= to {
        true => (from, to - from),
        // A line broken before anything was on it.
        false => (within.x, 0.0),
    };
    frames.push(FrameFragment {
        x,
        y,
        width,
        height,
        anchor: within.anchor,
        kind: FrameKind::Line,
    });
}

/// Draws a half-open range of one flow's items at a stated offset, and all that goes on
/// beside them, for a page that there is no other of.
fn draw<'a>(items: &'a [Item], blocks: &'a [BlockRecord], here: Here, out: &mut Sheet<'a>) {
    draw_with(items, blocks, here, &mut Vec::new(), out);
}

/// The same with what is `going` on beside the flow, and what floats in that.
fn draw_with<'a>(
    items: &'a [Item],
    blocks: &'a [BlockRecord],
    here: Here,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    emit(items, blocks, here, going, out);
    for beside in going {
        beside.draw_floats(out);
    }
}

/// Draws a half-open range of one flow's items at a stated offset.
///
/// One function for the column and for every float, because they are the same
/// thing at different origins — and because a second copy of it is where a
/// float's backgrounds would quietly stop being clipped to the page.
///
/// What is `going` on beside the flow is drawn as well, but for what floats in it, and
/// what begins here is added to it.
fn emit<'a>(
    items: &'a [Item],
    blocks: &'a [BlockRecord],
    here: Here,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    begin(items, blocks, here, going, out);
    draw_boxes(items, blocks, here, going, out);
    draw_items(items, blocks, here, Within::default(), going, out);
}

#[cfg(test)]
thread_local! {
    /// How many items were looked at on this thread for a flow that begins beside them, and
    /// how many times one was gone on with on a page: what a test holds to what there is of
    /// both, so that a page which looks at all of a document's again fails and is not slow.
    pub(crate) static BESIDE_LOOKED: core::cell::Cell<usize> =
        const { core::cell::Cell::new(0) };
}

/// Counts what [`begin`] looks at, for a test alone.
#[inline]
fn look_beside(_count: usize) {
    #[cfg(test)]
    BESIDE_LOOKED.with(|looked| looked.set(looked.get().saturating_add(_count)));
}

/// Finds what of the flows beside this one is on the page: of those that were `going` on
/// already, and of those that begin among its items here.
///
/// One that is in a table goes on under the table's header, where the page has that again.
fn begin<'a>(
    items: &'a [Item],
    blocks: &[BlockRecord],
    here: Here,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    look_beside(going.len() + here.end.saturating_sub(here.start));
    let outer = std::mem::replace(&mut out.top, here.top());
    let header = here.cutting.above;
    let header = header.and_then(|added| Some((blocks.get(added.table)?, added.height)));
    for beside in going.iter_mut() {
        let is_in = |table: &BlockRecord| {
            let begun = table.first.is_some_and(|first| first <= beside.at);
            begun && beside.at < table.last
        };
        let under = header.filter(|(table, _)| is_in(table));
        beside.go_on(under.map_or(0.0, |(_, height)| height), out);
    }
    for (at, item) in items.iter().enumerate().take(here.end).skip(here.start) {
        if let ItemKind::Beyond(beyond) = &item.kind {
            going.push(Going::begin(beyond, at, item.y + here.offset, out));
        }
    }
    out.top = outer;
}

/// Draws the boxes that a half-open range of one flow's items is in, and those of what is
/// `going` on beside it.
///
/// **In tree order**, so an ancestor's background is under its descendants', and what a box
/// holds past its height, being in the box, is over that and under the boxes after it (CSS
/// 2.2 Appendix E).
fn draw_boxes<'a>(
    items: &[Item],
    blocks: &[BlockRecord],
    here: Here,
    going: &[Going<'a>],
    out: &mut Sheet<'a>,
) {
    let Here {
        start,
        end,
        offset,
        cutting,
        ..
    } = here;
    let beside = going
        .iter()
        .filter(|beside| !beside.is_with_its_item(start));
    let mut beside = beside.peekable();
    // Of a flow that is all on earlier pages there is nothing here but what goes on.
    let blocks = match start < end {
        true => blocks,
        false => &[],
    };
    for (record, block) in blocks.iter().enumerate() {
        if let Some(head) = block.first {
            while let Some(before) = beside.next_if(|before| before.at < head) {
                before.draw_boxes(out);
            }
        }
        if out.page.frames.is_none() && !draws(block) {
            continue;
        }
        let Some(head) = block.first else {
            continue;
        };
        let from = head.max(start);
        let to = block.last.min(end);
        if from >= to {
            continue;
        }
        // A decoration anchored on a band this page only half draws is only
        // half painted: the rest of it belongs to the page the rest of the
        // band is on. `Slice::WHOLE`'s two infinities are what make this a
        // no-op on every page that is cut between items rather than inside
        // one.
        let head_y = items[from].y;
        let mut box_top = head_y.max(head_y + cutting.of(from).from);
        let tail = &items[to - 1];
        let mut box_bottom = (tail.y + tail.height).min(tail.y + cutting.of(to - 1).to);
        if box_bottom < box_top {
            continue;
        }
        // `box-decoration-break: slice`'s cut edges: the box began on an
        // earlier page, or was cut inside its first item; it ends on a later
        // one, or is cut inside its last.
        let mut cut_top = from > head || box_top > head_y;
        let mut cut_bottom = to < block.last || box_bottom < tail.y + tail.height;
        // What a table has here again is in its box, and so in each box that the
        // table is in: the records before its own that have the item at that end
        // of the page. Its own edge is beyond it, `css-tables-3` §6.2, and
        // theirs are on other pages.
        let is_column = |added: &Added| record <= added.table + added.columns;
        if let Some(added) = cutting.above.filter(|_| from == start) {
            if record <= added.table {
                box_top -= added.height;
                cut_top &= record < added.table;
            } else if is_column(&added) {
                box_top -= added.rows;
            }
        }
        if let Some(added) = cutting.below.filter(|_| to == end) {
            if record <= added.table {
                box_bottom += added.height;
                cut_bottom &= record < added.table;
            } else if is_column(&added) {
                box_bottom += added.rows;
            }
        }
        // A page has one part of it, which each band here that is of it is in.
        let place = (box_top + offset, box_bottom - box_top);
        draw_box(block, place, (cut_top, cut_bottom), 0, out);
        // The picture, on the page that has the **room** it was given, and once: a box
        // cut across a page boundary has a fragment on each page, and a picture drawn
        // once per fragment would be drawn twice at two different heights. One that no
        // page has room for is on each that has some of it ([`high`]).
        if let Some(replaced) = &block.replaced {
            let top = items[head].y + replaced.top;
            let own = items.get(head..block.last).unwrap_or_default();
            let is_it = |item: &Item| matches!(item.kind, ItemKind::Picture);
            let at = own.iter().position(is_it).map_or(head, |at| head + at);
            if (from..to).contains(&at) {
                let window = (top + offset, cutting.of(at));
                high::sliced((0.0, replaced.height), window, out, |out| {
                    out.page.replaced.push(ReplacedFragment {
                        x: block.x + replaced.left,
                        y: top + offset + block.dy,
                        width: replaced.width,
                        height: replaced.height,
                        anchor: replaced.anchor,
                    });
                });
            }
        }
    }
    beside.for_each(|beside| beside.draw_boxes(out));
}

/// Draws a half-open range of one flow's items, and those of what is `going` on beside it,
/// to which what begins in one of them is added. The flow is in the box that `outer` is of.
fn draw_items<'a>(
    items: &'a [Item],
    blocks: &'a [BlockRecord],
    here: Here,
    outer: Within,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    let Here {
        start,
        end,
        offset,
        cutting,
        ..
    } = here;
    let above = std::mem::replace(&mut out.top, here.top());
    let inside = within(blocks, (start, end), outer, &out.page);
    let mut met = Vec::new();
    let mut beside = 0;
    while let Some(going) = going.get_mut(beside).filter(|going| going.at < start) {
        going.draw_items(None, out);
        beside += 1;
    }
    for (at, item) in items.iter().enumerate().take(end).skip(start) {
        let within = inside.get(at - start).copied().unwrap_or_default();
        let before = met.len();
        match &item.kind {
            ItemKind::Line(line) if is_high(item.height, out.height) => {
                let window = (item.y + offset, cutting.of(at));
                let place = (0.0, item.height);
                high::draw_line(line, place, window, within, &mut met, out);
            }
            ItemKind::Line(line) => {
                let place = (item.y + offset, item.height);
                frame_line(line, place, within, &mut out.page);
                draw_line(line, item.y + offset + line.baseline, &mut met, out);
            }
            // A band is a flow of its own at the band's origin, and it is cut
            // by height where this one is cut by index -- so it has its own
            // function rather than this one recursing. One function still, and
            // the same reason: every band in the book goes through
            // [`draw_held`], nested or not and cut or not, so a nested table's
            // backgrounds cannot quietly stop being drawn and a cut band's
            // cannot quietly stop being clipped.
            ItemKind::Rows(band) | ItemKind::FlexLine(band) | ItemKind::Columns(band) => {
                let window = cutting.of(at);
                let held = band.as_ref().into();
                out.on = at;
                draw_held(held, item.y + offset, window, within, &mut met, out);
            }
            ItemKind::Margin(_)
            | ItemKind::Edge
            | ItemKind::Picture
            | ItemKind::Room { .. }
            | ItemKind::Beyond(_) => {}
        }
        for inner in met.iter_mut().skip(before) {
            (inner.at, inner.is_in) = (at, true);
        }
        while let Some(going) = going.get_mut(beside).filter(|going| going.at == at) {
            if going.is_in {
                going.draw_boxes(out);
            }
            going.draw_items((!going.is_in).then_some(within), out);
            beside += 1;
        }
    }
    if !met.is_empty() {
        going.append(&mut met);
        crate::sort::by_key(going, |going| going.at);
    }
    out.top = above;
}

/// Whether anything of a box is on the page: its decorations, its picture or its
/// clip, or a background that others have their parts of.
fn draws(block: &BlockRecord) -> bool {
    let is_ground = matches!(block.ground, Ground::Is(_));
    block.painted || block.replaced.is_some() || block.clip.any() || is_ground
}

/// Draws what a page has of one box, its border box there `height` high from
/// `top` down: its background and borders, and the clip of what is in it.
///
/// `from` is the first of the items that it is in this part of, or anything before that
/// where there is no other part.
///
/// `cut` says which of its two edges, the upper and the lower, are not the box's
/// own but where a page, or the cut through a band, goes through it. It has no
/// border there and no round corner: `css-break-3` §5.4's `slice`, the initial
/// value of `box-decoration-break`, draws the box as if nothing broke it and
/// cuts it then.
fn draw_box(
    block: &BlockRecord,
    (top, height): (f64, f64),
    cut: (bool, bool),
    from: usize,
    out: &mut Sheet<'_>,
) {
    let area = match block.ground {
        Ground::None => None,
        Ground::Is(number) => {
            let area = BackgroundArea {
                x: block.x,
                y: top + block.dy,
                width: block.width,
                height: height.max(0.0),
            };
            out.grounds.insert((number, from), area);
            None
        }
        Ground::In(number) | Ground::Beside(number) => {
            let part = match block.ground {
                Ground::In(_) => out.on,
                _ => usize::MAX,
            };
            let to = out.grounds.range(..=(number, part)).next_back();
            to.filter(|((of, _), _)| *of == number)
                .map(|(_, area)| *area)
        }
    };
    let out = &mut out.page;
    frame_box(block, top, height, out);
    // CSS 2.2 §9.4.3's offset, which the flow deliberately does not carry: a
    // relatively positioned box keeps its place in the column and only its ink
    // moves.
    let y = top + block.dy;
    let height = height.max(0.0);
    let border_width = Sides {
        top: if cut.0 { 0.0 } else { block.border_width.top },
        bottom: if cut.1 {
            0.0
        } else {
            block.border_width.bottom
        },
        ..block.border_width
    };
    if block.clip.any() {
        clip(block, (y, height), &border_width, cut, out);
    }
    if !block.painted {
        return;
    }
    let paint = block.paint.as_deref();
    out.boxes.push(BoxFragment {
        x: block.x,
        y,
        width: block.width,
        height,
        background: block.background,
        border_width,
        border_style: block.border_style,
        border_color: block.border_color,
        radius: corner_radii(paint, block.width, height, cut.0, cut.1),
        outline: paint.and_then(|paint| paint.outline),
        image: paint
            .and_then(|paint| paint.image.clone())
            .map(|image| BackgroundLayer { area, ..image }),
        shadows: paint.map_or_else(Vec::new, |paint| paint.shadows.clone()),
        anchor: block.anchor,
    });
}

/// Lists the border box of `block` on this page, its top at `y` but for its
/// relative offset. A record that is neither a box nor drawn stands for one that is
/// in another flow, and is listed there.
fn frame_box(block: &BlockRecord, y: f64, height: f64, out: &mut Page) {
    let kind = match block.order {
        Some(order) => FrameKind::Box { order },
        None if block.painted => FrameKind::Drawing,
        None => return,
    };
    if let Some(frames) = &mut out.frames {
        frames.push(FrameFragment {
            x: block.x,
            y: y + block.dy,
            width: block.width,
            height: height.max(0.0),
            anchor: block.anchor,
            kind,
        });
    }
}

/// Draws one line box whose baseline is at `baseline` on the page: its runs,
/// what a formula set on it paints, and its atomic boxes.
///
/// One function for the column's lines and a band's, so that neither of the two
/// walks gets to forget one of the three.
///
/// What goes on beside a flow in one of the boxes is added to `going`.
fn draw_line<'a>(
    line: &'a LineBox,
    baseline: f64,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    for run in &line.runs {
        draw_run(run, baseline, out);
    }
    if let Some(formula) = &line.math {
        out.page
            .boxes
            .extend(formula.decorations.iter().map(|decoration| BoxFragment {
                y: decoration.y + baseline,
                ..decoration.clone()
            }));
    }
    for placed in &line.boxes {
        draw_placed(line, placed, baseline, going, out);
    }
}

/// Draws one run of a line whose baseline is at `baseline` on the page.
fn draw_run(run: &TextRun, baseline: f64, out: &mut Sheet<'_>) {
    let mut run = run.clone();
    // **Added, not assigned.** A run's `y` inside a line box is CSS 2.2
    // §10.8.1's shift from the baseline, which [`LineBox`] documents and
    // `vertical-align` is; this is where the two become one number on a
    // page. A formula's are where its layout has them on the line.
    if run.math.is_none() {
        run.rise = 0.0 - run.y;
    }
    run.y += baseline;
    out.page.runs.push(run);
}

/// Draws one of §9.2.2's atomic boxes, a flow of its own hung from the baseline of the
/// line that it is on. Its runs keep their own reading-order stamps, so an `inline-block`
/// reads where it was written.
fn draw_placed<'a>(
    line: &LineBox,
    placed: &'a InlineBox,
    baseline: f64,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    // A box inside a formula is a part of the formula's, and the formula
    // is what stands on a line.
    if line.math.is_none() {
        out.page.atomics.push(atomic_on(placed, baseline));
    }
    let offset = baseline + placed.dy;
    let here = Here {
        place: out.top + offset,
        ..Here::all(placed.items.len(), offset)
    };
    let mut own = Vec::new();
    emit(&placed.items, &placed.blocks, here, &mut own, out);
    going.append(&mut own);
}

/// The record of an atomic box placed on a line whose baseline is at
/// `baseline` on the page: its margin box, and the unit the line set for it
/// with its `y` on the page, as the line's runs are given theirs.
fn atomic_on(placed: &InlineBox, baseline: f64) -> AtomicFragment {
    let mut unit = placed.unit.clone();
    unit.y += baseline;
    AtomicFragment {
        x: unit.x,
        y: baseline + placed.dy,
        width: unit.width,
        height: placed.height,
        anchor: unit.anchor,
        unit,
    }
}

/// One clipping box's fragment on this page, as its padding box.
///
/// `top` and `height` are the **border box's** on this page, and `border` what
/// it has of a border there, which is taken off: an edge a page boundary cut has
/// none and is left where the cut put it, since the page clips that edge
/// already. An axis the box does not clip is unbounded, for
/// [`crate::ClipFragment`]'s reason.
fn clip(
    block: &BlockRecord,
    (top, height): (f64, f64),
    border: &Sides<f64>,
    (cut_top, cut_bottom): (bool, bool),
    out: &mut Page,
) {
    let Some(anchor) = block.anchor else {
        return;
    };
    let (x, width) = if block.clip.x {
        (
            block.x + border.left,
            (block.width - border.left - border.right).max(0.0),
        )
    } else {
        (f64::NEG_INFINITY, f64::INFINITY)
    };
    let (y, tall) = if block.clip.y {
        (
            top + border.top,
            (height - border.top - border.bottom).max(0.0),
        )
    } else {
        (f64::NEG_INFINITY, f64::INFINITY)
    };
    // §5.3: the padding edge's curve is the border edge's less the border
    // width on each axis. A clip unbounded in one axis has no corners.
    let radius = if block.clip.x && block.clip.y {
        let outer = corner_radii(
            block.paint.as_deref(),
            block.width,
            height,
            cut_top,
            cut_bottom,
        );
        let less = |(h, v): (f64, f64), across: f64, down: f64| {
            ((h - across).max(0.0), (v - down).max(0.0))
        };
        [
            less(outer[0], border.left, border.top),
            less(outer[1], border.right, border.top),
            less(outer[2], border.right, border.bottom),
            less(outer[3], border.left, border.bottom),
        ]
    } else {
        [(0.0, 0.0); 4]
    };
    out.clips.push(ClipFragment {
        anchor,
        x,
        y,
        width,
        height: tall,
        radius,
    });
}

/// A fragment's four corner radii, `css-backgrounds-3` §5, in CSS pixels.
///
/// §5.1 resolves a horizontal percentage against the border box's width and a
/// vertical one against its height; §5.5 then scales **every** radius by one
/// factor, the smallest `L / S` over the four sides where `S` is the sum of the
/// two radii meeting that side and `L` its length, when that is below one — so
/// a 30-pixel radius on a 40-pixel-high box becomes 20 at all four corners and
/// not only at the two that collided, which keeps a pill shape round.
///
/// **`width` and `height` are the fragment's**, so on a box cut across pages
/// both the percentages and the factor are the slice's: a short last slice of
/// a box with large radii has smaller corners than the unbroken box, where
/// `css-break-3` §5.4's `slice` would cut the unbroken box's shape. Stated in
/// `docs/features/epub.md`; the unbroken shape would need drawing under a clip
/// to the slice, since its corner can be taller than the slice is.
pub(crate) fn corner_radii(
    paint: Option<&BoxPaint>,
    width: f64,
    height: f64,
    cut_top: bool,
    cut_bottom: bool,
) -> [(f64, f64); 4] {
    let Some(paint) = paint else {
        return [(0.0, 0.0); 4];
    };
    let resolve = |length: LengthPercentage, of: f64| match length {
        LengthPercentage::Px(px) => px.max(0.0),
        LengthPercentage::Percent(percent) => (of * percent / 100.0).max(0.0),
    };
    let mut radii = paint.radius.map(|radius| {
        (
            resolve(radius.horizontal, width),
            resolve(radius.vertical, height),
        )
    });
    // `Corner::ALL`'s order: top-left, top-right, bottom-right, bottom-left.
    if cut_top {
        radii[0] = (0.0, 0.0);
        radii[1] = (0.0, 0.0);
    }
    if cut_bottom {
        radii[2] = (0.0, 0.0);
        radii[3] = (0.0, 0.0);
    }
    let sides = [
        (width, radii[0].0 + radii[1].0),
        (height, radii[1].1 + radii[2].1),
        (width, radii[2].0 + radii[3].0),
        (height, radii[3].1 + radii[0].1),
    ];
    let mut factor: f64 = 1.0;
    for (length, sum) in sides {
        if sum > 0.0 {
            factor = factor.min(length.max(0.0) / sum);
        }
    }
    if factor < 1.0 {
        for radius in &mut radii {
            radius.0 *= factor;
            radius.1 *= factor;
        }
    }
    radii
}

/// Draws one band, or a box on a line that is higher than a page, or the part of one that
/// belongs to this page.
///
/// `offset` puts the band's local origin in the page's coordinates. A band
/// that began on an earlier page gets a **negative** one, which is what lands
/// the item at band-local `window.from` on this page's top edge. `outer` is the
/// box the band is in.
///
/// What goes on beside a flow in it is added to `going`.
fn draw_held<'a>(
    held: Held<'a>,
    offset: f64,
    window: Slice,
    outer: Within,
    going: &mut Vec<Going<'a>>,
    out: &mut Sheet<'a>,
) {
    let mut own = Vec::new();
    look_beside(held.items.len());
    for (at, item) in held.items.iter().enumerate() {
        if let ItemKind::Beyond(beyond) = &item.kind {
            if window.holds(item.y) {
                own.push(Going::begin(beyond, at, item.y + offset, out));
            }
        }
    }
    let mut beside = own.iter().peekable();
    for block in held.blocks {
        if let Some(head) = block.first {
            while let Some(before) = beside.next_if(|before| before.at < head) {
                before.draw_boxes(out);
            }
        }
        if out.page.frames.is_none() && !draws(block) {
            continue;
        }
        let Some(head) = block.first else {
            continue;
        };
        if head >= block.last || block.last > held.items.len() {
            continue;
        }
        let first = head;
        let head = &held.items[first];
        let box_top = head.y.max(window.from);
        let tail = &held.items[block.last - 1];
        let box_bottom = (tail.y + tail.height).min(window.to);
        if box_bottom < box_top {
            continue;
        }
        let cut_top = box_top > head.y;
        let cut_bottom = box_bottom < tail.y + tail.height;
        let place = (box_top + offset, box_bottom - box_top);
        draw_box(block, place, (cut_top, cut_bottom), first, out);
        // A picture inside a band — a table cell, a flex item, a column — on
        // the page that has its top, and on each that has some of it where it is
        // higher than a page.
        if let (Some(replaced), Some(place)) = (&block.replaced, held.picture(block)) {
            high::sliced(place, (offset, window), out, |out| {
                out.page.replaced.push(ReplacedFragment {
                    x: block.x + replaced.left,
                    y: head.y + offset + block.dy + replaced.top,
                    width: replaced.width,
                    height: replaced.height,
                    anchor: replaced.anchor,
                });
            });
        }
    }
    beside.for_each(|beside| beside.draw_boxes(out));
    let inside = within(held.blocks, (0, held.items.len()), outer, &out.page);
    let mut own = own.into_iter();
    for (at, item) in held.items.iter().enumerate() {
        let within = inside.get(at).copied().unwrap_or_default();
        if is_high(item.height, out.height) {
            // What no page has room for is on each that has some of it, which is for
            // each thing in it to say: a margin may have pulled one up out of it.
            match &item.kind {
                ItemKind::Line(line) => {
                    let place = (item.y, item.height);
                    high::draw_line(line, place, (offset, window), within, going, out);
                    continue;
                }
                ItemKind::Rows(inner) | ItemKind::FlexLine(inner) | ItemKind::Columns(inner) => {
                    let window = window.under(item.y);
                    let held = inner.as_ref().into();
                    out.on = at;
                    draw_held(held, item.y + offset, window, within, going, out);
                    continue;
                }
                _ => {}
            }
        }
        if !window.holds(item.y) {
            continue;
        }
        match &item.kind {
            ItemKind::Line(line) => {
                let place = (item.y + offset, item.height);
                frame_line(line, place, within, &mut out.page);
                draw_line(line, item.y + offset + line.baseline, going, out);
            }
            // A band inside a band is atomic here for a line box's reason:
            // this cut is one height across every cell of the outer band, and
            // the inner one has cells of its own that the same height would
            // not cut in the same places. It is drawn whole on the page its
            // top is on.
            ItemKind::Rows(inner) | ItemKind::FlexLine(inner) | ItemKind::Columns(inner) => {
                let held = inner.as_ref().into();
                out.on = at;
                draw_held(held, item.y + offset, Slice::WHOLE, within, going, out);
            }
            ItemKind::Beyond(_) => {
                if let Some(mut beside) = own.next() {
                    beside.draw_items(Some(within), out);
                    going.push(beside);
                }
            }
            ItemKind::Margin(_) | ItemKind::Edge | ItemKind::Picture | ItemKind::Room { .. } => {}
        }
    }
}

fn warn(warnings: &mut Vec<(Warning, usize)>, warning: Warning) {
    if let Some(entry) = warnings.iter_mut().find(|(w, _)| *w == warning) {
        entry.1 += 1;
        return;
    }
    warnings.push((warning, 1));
}
