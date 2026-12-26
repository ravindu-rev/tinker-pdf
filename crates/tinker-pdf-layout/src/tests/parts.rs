//! A table laid out a part at a time ([`crate::part`]): its pages are those of the table
//! that is laid out at once, to the last bit, wherever the parts end.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_css::property::{BorderSpacing, Image, ImageRef, TableLayout};

use super::*;
use crate::part::{layout_part, NotInParts, Part};
use crate::Page;

/// The anchor of the table, and of the first row of its body.
const TABLE: u32 = 7;
const ROWS: u32 = 1000;

/// A document with a table whose rows can be given a few at a time.
#[derive(Clone)]
struct Doc {
    /// The box that the table is in, and what is before the table there.
    body: ComputedStyle,
    before: Vec<BoxNode>,
    table: ComputedStyle,
    /// Its captions, its columns and its header.
    head: Vec<BoxNode>,
    /// Its bodies, each with its rows.
    groups: Vec<(ComputedStyle, Vec<BoxNode>)>,
    footer: Option<BoxNode>,
    after: Vec<BoxNode>,
    /// What is after the box that the table is in.
    under: Vec<BoxNode>,
    page: (f64, f64),
}

/// A table as wide as what holds it, its columns ruled by its first row.
fn ruled() -> ComputedStyle {
    let mut style = styled(Display::Table);
    style.table_layout = TableLayout::Fixed;
    style.width = Size::Length(LengthPercentage::Percent(100.0));
    style
}

fn doc(rows: Vec<BoxNode>) -> Doc {
    Doc {
        body: block(),
        before: Vec::new(),
        table: ruled(),
        head: Vec::new(),
        groups: vec![(styled(Display::TableRowGroup), rows)],
        footer: None,
        after: Vec::new(),
        under: Vec::new(),
        page: (100.0, 60.0),
    }
}

/// What a document came to in parts.
struct InParts {
    pages: Vec<Page>,
    warnings: Vec<(Warning, usize)>,
    /// How many rows the longest part had.
    held: usize,
    /// The boxes that clip and the pictures on any page of each part, and the first row
    /// that it had.
    known: Vec<(usize, BTreeSet<u32>)>,
}

impl Doc {
    fn rows(&self) -> usize {
        self.groups.iter().map(|(_, rows)| rows.len()).sum()
    }

    /// The tree with the rows from `from` to `to`, and with what is after the table where
    /// they are the last.
    fn tree(&self, from: usize, to: usize, is_last: bool) -> BoxNode {
        let mut table = self.head.clone();
        let mut at = 0;
        for (style, rows) in &self.groups {
            let numbered = rows.iter().enumerate();
            let kept = numbered.filter(|(row, _)| (from..to).contains(&(at + row)));
            let kept = kept.map(|(row, node)| {
                let anchor = ROWS + u32::try_from(at + row).expect("few rows");
                node.clone().with_anchor(anchor)
            });
            let kept: Vec<BoxNode> = kept.collect();
            if !kept.is_empty() {
                table.push(BoxNode::element(style.clone(), kept));
            }
            at += rows.len();
        }
        table.extend(self.footer.clone());
        let table = BoxNode::element(self.table.clone(), table).with_anchor(TABLE);
        let mut children = self.before.clone();
        children.push(table);
        if is_last {
            children.extend(self.after.iter().cloned());
        }
        let body = BoxNode::element(self.body.clone(), children);
        if self.under.is_empty() {
            return body;
        }
        let mut children = vec![body];
        if is_last {
            children.extend(self.under.iter().cloned());
        }
        BoxNode::element(block(), children)
    }

    fn whole(&self) -> Layout {
        run(&self.tree(0, self.rows(), true), self.page.0, self.page.1)
    }

    /// The same, `step` rows more in each part than in the one before it: the first is the
    /// last only for [`ONE`].
    fn in_parts(&self, step: usize) -> Result<InParts, Refusal> {
        let mut out = InParts {
            pages: Vec::new(),
            warnings: Vec::new(),
            held: 0,
            known: Vec::new(),
        };
        let mut budget = Budget::new(&Limits::DEFAULT);
        let (mut from, mut to, mut mark) = (0, 0, None);
        loop {
            // The last part is asked for when every row has been given already.
            let goes_on = step != ONE && to < self.rows();
            to = to.saturating_add(step).min(self.rows());
            out.held = out.held.max(to - from);
            let number = |row: usize| ROWS + u32::try_from(row).expect("few rows");
            let part = Part {
                table: TABLE,
                rows: number(from)..number(to),
                from: mark.as_ref(),
                goes_on,
            };
            let laid = layout_part(
                &self.tree(from, to, !goes_on),
                &METRICS,
                &Options::new(self.page.0, self.page.1),
                &Limits::DEFAULT,
                &mut budget,
                &part,
            )?;
            crate::flow::tell(&mut out.warnings, &laid.layout.warnings);
            let known = laid.layout.pages.iter().flat_map(|page| {
                let pictures = page.replaced.iter().filter_map(|picture| picture.anchor);
                pictures.chain(page.clips.iter().map(|clip| clip.anchor))
            });
            out.known.push((from, known.collect()));
            let pages = laid.layout.pages.get(laid.whole);
            out.pages.extend(pages.unwrap_or_default().iter().cloned());
            if !goes_on {
                return Ok(out);
            }
            if let Some(left) = &laid.mark {
                from = usize::try_from(left.row() - ROWS).expect("few rows");
            }
            mark = laid.mark;
        }
    }

    /// Holds the pages in parts of each of `steps` rows to those of the whole table.
    fn is_the_same_in(&self, steps: &[usize], what: &str) {
        let whole = self.whole();
        let told = whole.warnings.clone();
        let whole = shown(&whole.pages);
        for step in steps {
            let parts = match self.in_parts(*step) {
                Ok(parts) => parts,
                Err(refusal) => panic!("{what}, {step} rows a part: {refusal}"),
            };
            let pages = shown(&parts.pages);
            for (at, (whole, part)) in whole.iter().zip(&pages).enumerate() {
                if let Some(difference) = between(whole, part) {
                    panic!("{what}, {step} rows a part: page {at}: {difference}");
                }
            }
            assert_eq!(whole.len(), pages.len(), "{what}, {step} rows a part");
            let mut warnings = parts.warnings;
            crate::part::in_order(&mut warnings);
            assert_eq!(told, warnings, "{what}, {step} rows a part");
        }
    }

    /// Why it is refused in parts, whatever those are.
    fn refused(&self) -> NotInParts {
        let whys: Vec<NotInParts> = [1, 3, 100, ONE]
            .iter()
            .map(|step| match self.in_parts(*step) {
                Err(Refusal::NotInParts(why)) => why,
                Err(refusal) => panic!("{refusal}"),
                Ok(_) => panic!("it is laid out {step} rows a part"),
            })
            .collect();
        assert!(whys.iter().all(|why| *why == whys[0]), "{whys:?}");
        whys[0]
    }
}

/// Each page as it reads: the numbers of the reading order as how many are before them,
/// for in parts there are gaps where a painted row is on an earlier page, and those of
/// the paragraphs, which count what each part has, left out.
fn shown(pages: &[Page]) -> Vec<String> {
    let mut pages = pages.to_vec();
    let orders = pages.iter().flat_map(|page| {
        let units = page.atomics.iter().map(|atomic| atomic.unit.order);
        page.runs.iter().map(|run| run.order).chain(units)
    });
    let mut ranks: BTreeMap<usize, usize> = orders.map(|order| (order, 0)).collect();
    for (rank, (_, place)) in ranks.iter_mut().enumerate() {
        *place = rank;
    }
    let plain = |page: &mut Page, ranks: &BTreeMap<usize, usize>| {
        let units = page.atomics.iter_mut().map(|atomic| &mut atomic.unit);
        for run in page.runs.iter_mut().chain(units) {
            run.order = ranks.get(&run.order).copied().unwrap_or_default();
            run.paragraph = 0;
        }
    };
    for page in &mut pages {
        plain(page, &ranks);
        for copy in &mut page.repeated {
            plain(copy, &BTreeMap::new());
        }
    }
    pages.iter().map(|page| format!("{page:#?}")).collect()
}

/// The first line that two pages do not have in common, with those before it.
fn between(whole: &str, part: &str) -> Option<String> {
    let whole: Vec<&str> = whole.lines().collect();
    let part: Vec<&str> = part.lines().collect();
    let same = whole
        .iter()
        .zip(&part)
        .take_while(|(one, other)| one == other);
    let at = same.count();
    let around = |lines: &[&str]| {
        let end = lines.len().min(at + 12);
        lines[at.saturating_sub(12).min(end)..end].join("\n")
    };
    (at < whole.len().max(part.len())).then(|| {
        let [whole, part] = [around(&whole), around(&part)];
        format!("at once\n{whole}\nand in parts\n{part}")
    })
}

/// Rows of one cell each, which are twelve points high.
fn count(rows: usize) -> Vec<BoxNode> {
    let number = |row: usize| row_of(vec![cell_of(&row.to_string())]);
    (1..=rows).map(number).collect()
}

/// Every row in one part, which is the last.
const ONE: usize = usize::MAX;

/// Every way to end a part.
const STEPS: [usize; 7] = [1, 2, 3, 5, 8, 100, ONE];

/// **The pages are those of the whole table**, whatever is before and after it, however
/// far down the first page it begins, and where its last row ends a page.
#[test]
fn a_table_in_parts_has_the_pages_that_it_has_at_once() {
    for rows in [1, 4, 5, 6, 10, 23] {
        let mut plain = doc(count(rows));
        plain.is_the_same_in(&STEPS, &format!("{rows} rows"));
        plain.before = vec![para("above it"), para("and again")];
        plain.after = vec![para("below it"), para("and on, and on, and on, and on")];
        plain.is_the_same_in(&STEPS, &format!("{rows} rows between two paragraphs"));
    }
}

/// The columns are those of the header, or of the first row where there is none, and what
/// a later one says of them is nothing to a fixed table.
#[test]
fn the_columns_are_the_first_rows_in_every_part() {
    let wide = |width: f64, body: &str| {
        let mut style = styled(Display::TableCell);
        style.width = Size::Length(LengthPercentage::Px(width));
        BoxNode::element(style, vec![text(body)])
    };
    let mut rows = vec![row_of(vec![wide(20.0, "a"), cell_of("bb bb bb bb")])];
    rows.extend((0..12).map(|_| row_of(vec![wide(70.0, "c d"), cell_of("e f g h")])));
    let mut table = doc(rows);
    table.is_the_same_in(&STEPS, "the first row's");
    let head = row_of(vec![wide(60.0, "H"), cell_of("I J K")]);
    table.head = vec![group_of(Display::TableHeaderGroup, vec![head])];
    table.is_the_same_in(&STEPS, "the header's");
}

/// What the header and the footer look like on each page is what the first row makes of
/// them, also where the borders collapse and the rows' are not all the same; the last
/// row's are against the footer under it.
#[test]
fn a_header_and_a_footer_are_on_each_page_of_every_part() {
    let cell = |border: f64, body: &str| {
        let style = bordered(styled(Display::TableCell), border);
        BoxNode::element(style, vec![text(body)])
    };
    for collapse in [BorderCollapse::Separate, BorderCollapse::Collapse] {
        for last in [2.0, 7.0] {
            let mut rows: Vec<BoxNode> = (0..14)
                .map(|row| row_of(vec![cell(2.0 + f64::from(row % 3), "x"), cell(1.0, "y")]))
                .collect();
            rows.push(row_of(vec![cell(last, "last"), cell(last, "row")]));
            let mut table = doc(rows);
            table.page = (100.0, 120.0);
            table.table.border_collapse = collapse;
            let head = row_of(vec![cell(3.0, "H"), cell(1.0, "I")]);
            let foot = row_of(vec![cell(1.0, "F"), cell(1.0, "G")]);
            table.head = vec![BoxNode::element(
                kept(Display::TableHeaderGroup),
                vec![head],
            )];
            table.footer = Some(BoxNode::element(
                kept(Display::TableFooterGroup),
                vec![foot],
            ));
            table.after = vec![para("after")];
            table.is_the_same_in(&STEPS, &format!("{collapse:?}, {last}"));
        }
    }
}

/// **The footer that a page has again is under a row like the first** in a table that is
/// laid out by that: it has the borders there that it has under the first row, and not the
/// last one's, which is on another page. Where every row has a part in how the table is laid
/// out, it is as it is under the last.
#[test]
fn a_repeated_footer_has_the_borders_it_has_under_the_first_row() {
    let cell = |border: f64, body: &str| {
        let style = bordered(styled(Display::TableCell), border);
        BoxNode::element(style, vec![text(body)])
    };
    let mut rows: Vec<BoxNode> = (0..7).map(|_| row_of(vec![cell(2.0, "x")])).collect();
    rows.push(row_of(vec![cell(10.0, "last")]));
    let mut table = doc(rows);
    table.table.border_collapse = BorderCollapse::Collapse;
    table.page = (100.0, 80.0);
    table.footer = Some(BoxNode::element(
        kept(Display::TableFooterGroup),
        vec![row_of(vec![cell(1.0, "F")])],
    ));
    let top = |page: &Page| -> Vec<f64> {
        let boxes = page.boxes.iter();
        boxes.map(|one| one.border_width.top).collect()
    };
    // Those of each page's copy, and of the last box there is.
    let borders = |laid: &Layout| -> (Vec<Vec<f64>>, Option<f64>) {
        let copies = laid.pages.iter().flat_map(|page| page.repeated.iter());
        let end = laid.pages.last().map(top).unwrap_or_default();
        (copies.map(top).collect(), end.last().copied())
    };
    let half_the_first = vec![vec![1.0], vec![1.0]];
    let half_the_last = 5.0;
    assert_eq!(
        borders(&table.whole()),
        (half_the_first, Some(half_the_last))
    );
    table.table.table_layout = TableLayout::Auto;
    assert_eq!(
        borders(&table.whole()),
        (vec![vec![half_the_last]; 2], Some(half_the_last))
    );
}

/// A line between two rows is of all that is stated at it, and one at the end of the table
/// of its own border as well. Rows with nothing in them put more than one row at a line, so
/// a part waits for the next with something in it, and has the last such over that.
#[test]
fn collapsed_lines_are_the_same_in_every_part() {
    let cell = |border: f64, body: &str| {
        let style = bordered(styled(Display::TableCell), border);
        BoxNode::element(style, vec![text(body)])
    };
    let empty = |border: f64| BoxNode::element(bordered(styled(Display::TableRow), border), vec![]);
    let mut high = styled(Display::TableRow);
    high.height = Size::Length(LengthPercentage::Px(9.0));
    let mut rows = vec![empty(0.0), row_of(vec![cell(1.0, "a"), cell(2.0, "b")])];
    for at in 0..9u32 {
        rows.extend((0..at % 4).map(|_| empty(f64::from(at))));
        rows.push(row_of(vec![cell(f64::from(at % 5), "c")]));
        rows.push(row_of(vec![cell(3.0, "d"), cell(1.0, "e")]));
    }
    rows.extend([BoxNode::element(high, Vec::new()), empty(1.0), empty(0.0)]);
    let head = vec![row_of(vec![cell(1.0, "H")]), empty(2.0)];
    let foot = vec![empty(2.0), row_of(vec![cell(2.0, "F")]), empty(0.0)];
    let mut table = doc(rows.clone());
    table.table = bordered(ruled(), 6.0);
    table.table.border_collapse = BorderCollapse::Collapse;
    table
        .groups
        .push((bordered(styled(Display::TableRowGroup), 4.0), rows));
    table.page = (100.0, 90.0);
    table.is_the_same_in(&STEPS, "rows with cells missing");
    table.head = vec![BoxNode::element(kept(Display::TableHeaderGroup), head)];
    table.is_the_same_in(&STEPS, "rows with cells missing, and a header");
    table.footer = Some(BoxNode::element(kept(Display::TableFooterGroup), foot));
    table.after = vec![para("after")];
    table.is_the_same_in(&STEPS, "rows with cells missing, a header and a footer");
}

/// Rows that a cell spans stay together, wherever a part ends among them.
#[test]
fn a_part_that_ends_in_a_span_waits_for_the_rest_of_it() {
    let tall = |rows: u32, body: &str| cell_of(body).with_span(1, rows);
    let mut rows = Vec::new();
    for at in 0..8 {
        rows.push(row_of(vec![tall(1 + at % 4, "s"), cell_of("a")]));
        rows.extend((0..at % 4).map(|_| row_of(vec![cell_of("b")])));
    }
    let mut table = doc(rows);
    table.is_the_same_in(&STEPS, "spans");
    // One to the end of its group, with a group after that.
    let mut open = vec![row_of(vec![tall(0, "z"), cell_of("c")])];
    open.extend((0..9).map(|_| row_of(vec![cell_of("d")])));
    table.groups.push((styled(Display::TableRowGroup), open));
    table
        .groups
        .push((styled(Display::TableRowGroup), count(5)));
    table.is_the_same_in(&STEPS, "a span to the end of a group");
    // And one past it, which is told of once.
    let past = vec![
        row_of(vec![tall(9, "p"), cell_of("e")]),
        row_of(vec![cell_of("f")]),
    ];
    table
        .groups
        .push((styled(Display::TableRowGroup), past.clone()));
    table.groups.push((styled(Display::TableRowGroup), past));
    table.is_the_same_in(&STEPS, "a span past its group");
    let told = table.whole().warnings;
    assert_eq!(told, [(Warning::RowspanPastTheRowGroup, 1)]);
}

/// A page break is asked for over and under rows and groups, and not to be in one.
#[test]
fn breaks_and_keeps_are_the_same_in_every_part() {
    let row = |before: PageBreak, after: PageBreak, body: &str| {
        let mut style = styled(Display::TableRow);
        style.page_break_before = before;
        style.page_break_after = after;
        BoxNode::element(style, vec![cell_of(body)])
    };
    let auto = PageBreak::Auto;
    let mut rows = count(3);
    rows.push(row(PageBreak::Always, auto, "p"));
    rows.extend(count(2));
    rows.push(row(auto, PageBreak::Always, "q"));
    rows.push(row(auto, PageBreak::Avoid, "r"));
    rows.extend(count(3));
    rows.extend((0..4).map(|_| row(PageBreak::Avoid, auto, "s")));
    rows.extend(count(2));
    let mut table = doc(rows.clone());
    table.is_the_same_in(&STEPS, "breaks of rows");
    table.groups.push((kept(Display::TableRowGroup), count(3)));
    table.groups.push((kept(Display::TableRowGroup), count(9)));
    let mut own = styled(Display::TableRowGroup);
    own.page_break_before = PageBreak::Always;
    own.page_break_after = PageBreak::Always;
    table.groups.push((own, count(4)));
    table.groups.push((styled(Display::TableRowGroup), rows));
    table.before = vec![para("over it")];
    table.after = vec![para("under it")];
    table.is_the_same_in(&STEPS, "breaks and keeps of groups");
    table.table.page_break_before = PageBreak::Always;
    table.table.page_break_after = PageBreak::Always;
    table.is_the_same_in(&STEPS, "breaks of the table");
}

/// A row higher than a page is cut where it is in the whole table, and what of it is on
/// the pages before is not drawn again; one too high for the header and the footer beside
/// it has the page to itself.
#[test]
fn a_row_higher_than_a_page_is_cut_the_same_in_every_part() {
    let long = "a b c d e f g h i j k l m n o p q r s t u v w x y z ".repeat(3);
    let mut rows = count(3);
    rows.push(row_of(vec![cell_of(&long)]));
    rows.extend(count(4));
    rows.push(row_of(vec![cell_of(&long)]));
    rows.push(row_of(vec![cell_of(&long)]));
    let mut huge = styled(Display::TableCell);
    huge.font_size = 55.0;
    rows.push(row_of(vec![BoxNode::element(
        huge.clone(),
        vec![BoxNode::text(huge, "W")],
    )]));
    rows.extend(count(4));
    let mut table = doc(rows);
    table.page = (60.0, 72.0);
    table.is_the_same_in(&STEPS, "long rows");
    table.head = vec![BoxNode::element(
        kept(Display::TableHeaderGroup),
        rows_of("H"),
    )];
    table.footer = Some(BoxNode::element(
        kept(Display::TableFooterGroup),
        rows_of("F"),
    ));
    table.is_the_same_in(&STEPS, "long rows between a header and a footer");
}

/// The table is under what floats before it, beside which it does not fit, and a float
/// that is higher than a page goes on beside its rows and no further than it does.
#[test]
fn floats_before_the_table_are_drawn_once() {
    let mut table = doc(count(20));
    table.before = vec![float_box(Float::Left, 30.0, "F"), para("x y z")];
    table.after = vec![float_box(Float::Right, 20.0, "G"), para("t u v w x y z")];
    table.is_the_same_in(&STEPS, "a float");
    // Narrow enough to stand beside it.
    table.table.width = Size::Length(LengthPercentage::Px(40.0));
    let mut tall = block();
    tall.float = Float::Right;
    tall.width = Size::Length(LengthPercentage::Px(30.0));
    let lines = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
    table.before = vec![BoxNode::element(tall, vec![text(lines)])];
    table.is_the_same_in(&STEPS, "a table beside a float");
}

/// What is out of the flow in a cell is where the cell is, with a cell that is its
/// containing block or a box in it that is, and is drawn once if it goes on.
#[test]
fn what_is_positioned_in_a_cell_goes_with_it() {
    let placed = |top: f64, body: &str| {
        let mut style = block();
        style.position = Position::Absolute;
        style.inset.top = Inset::Length(LengthPercentage::Px(top));
        style.inset.right = Inset::Length(LengthPercentage::Px(0.0));
        style.width = Size::Length(LengthPercentage::Px(20.0));
        BoxNode::element(style, vec![text(body)])
    };
    let mut relative = styled(Display::TableCell);
    relative.position = Position::Relative;
    let mut rows = Vec::new();
    for at in 0..16 {
        rows.push(row_of(vec![BoxNode::element(
            relative.clone(),
            vec![
                text(&format!("r{at}")),
                placed(f64::from(at % 5) * 9.0, "a b c d"),
            ],
        )]));
    }
    let mut table = doc(rows);
    table.after = vec![para("after")];
    table.is_the_same_in(&STEPS, "positioned in cells");
    // Before the table and in its header, against the page box and against the table's
    // own holder.
    table.before = vec![placed(130.0, "P Q R"), para("x")];
    table.head = vec![group_of(
        Display::TableHeaderGroup,
        vec![row_of(vec![BoxNode::element(
            styled(Display::TableCell),
            vec![text("H"), placed(70.0, "S T U V")],
        )])],
    )];
    table.is_the_same_in(&STEPS, "positioned over the rows");
}

/// A box that is on every page is on each, one that stands where a page has it in the flow
/// as well.
#[test]
fn what_is_on_every_page_is_on_those_of_every_part() {
    let mut style = block();
    style.position = Position::Fixed;
    let fixed = BoxNode::element(style.clone(), vec![text("fixed")]);
    style.inset.bottom = Inset::Length(LengthPercentage::Px(0.0));
    let at_the_foot = BoxNode::element(style, vec![text("foot")]);
    for lines in [1, 9] {
        let mut table = doc(count(24));
        table.before = (0..lines).map(|_| para("over")).collect();
        table.before.push(fixed.clone());
        table.before.push(at_the_foot.clone());
        table.after = vec![para("after")];
        table.is_the_same_in(&STEPS, &format!("{lines} lines over the table"));
    }
}

/// Margins, borders and padding of the table and of what it is in, a caption, and columns
/// that are painted.
#[test]
fn a_table_has_its_own_edges_and_caption_in_every_part() {
    let mut column = styled(Display::TableColumn);
    column.width = Size::Length(LengthPercentage::Px(25.0));
    column.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 200,
    };
    let two = |at: usize| row_of(vec![cell_of("l"), cell_of(&at.to_string())]);
    let mut table = doc((0..19).map(two).collect());
    table.head = vec![
        BoxNode::element(styled(Display::TableCaption), vec![text("Caption of it")]),
        BoxNode::element(column, Vec::new()),
        BoxNode::element(kept(Display::TableHeaderGroup), vec![two(99)]),
    ];
    table.body = bordered(block(), 1.0);
    table.body.margin = Sides::all(px(3.0));
    table.body.padding = Sides::all(LengthPercentage::Px(2.0));
    table.table = bordered(ruled(), 2.0);
    table.table.width = Size::Auto;
    table.table.margin.top = px(5.0);
    table.table.margin.bottom = px(7.0);
    table.table.padding = Sides::all(LengthPercentage::Px(1.0));
    table.table.border_spacing = BorderSpacing {
        horizontal: 1.0,
        vertical: 3.0,
    };
    table.page = (110.0, 130.0);
    table.after = vec![para("after")];
    // A whole table with no width is laid out by its contents, and one in parts is as wide
    // as what holds it: what is left of a hundred and ten after the margins, the borders
    // and the padding of both.
    let in_parts = table.in_parts(4).expect("it can be laid out in parts");
    table.table.width = Size::Length(LengthPercentage::Px(110.0 - 12.0 - 6.0));
    let stated = table.in_parts(7).expect("it can be laid out in parts");
    assert_eq!(shown(&in_parts.pages), shown(&stated.pages));
    table.is_the_same_in(&STEPS, "a table with edges");
}

/// **What is kept does not grow with the table**: the rows of two pages or so, for a part
/// ends when a page is done.
#[test]
fn a_part_keeps_the_rows_of_the_page_that_is_not_done() {
    let held = |rows: usize| {
        let parts = doc(count(rows)).in_parts(3).expect("a plain table");
        assert_eq!(parts.pages.len(), rows.div_ceil(5));
        parts.held
    };
    let few = held(50);
    assert_eq!(few, held(500));
    assert!(few <= 12, "{few} rows are kept, with five on a page");
}

/// What the pages that are done cannot know is refused by its name, whatever the parts.
#[test]
fn what_turns_on_the_rows_to_come_is_refused_by_name() {
    let positioned = |inset: &dyn Fn(&mut Sides<Inset>)| {
        let mut style = block();
        style.position = Position::Absolute;
        inset(&mut style.inset);
        BoxNode::element(style, vec![text("P")]).with_anchor(50)
    };
    let zero = Inset::Length(LengthPercentage::Px(0.0));
    let plain = || doc(count(17));

    // A row with more columns than there are.
    let mut wide = count(17);
    wide[8] = row_of(vec![cell_of("a"), cell_of("b")]);
    assert_eq!(
        doc(wide).refused(),
        NotInParts::Columns {
            row: Some(ROWS + 8),
            columns: 1
        }
    );

    // A row that is a block, and one that is a cell: each is in a row that nobody gave.
    for display in [Display::Block, Display::TableCell] {
        let mut other = count(17);
        other[4].style.display = display;
        assert_eq!(
            doc(other).refused(),
            NotInParts::Row(Some(ROWS + 4)),
            "{display:?}"
        );
    }

    // A row that nobody gave, by the name of the group that it is in.
    let mut own = plain();
    let anchor = ROWS + 40;
    let given = own.groups.remove(0).1.into_iter().enumerate();
    let given = given.map(|(at, row)| row.with_anchor(ROWS + 1 + at as u32));
    let made = row_of(vec![cell_of("own")]).with_anchor(anchor);
    let rows = given.chain([made]).collect();
    let group = group_of(Display::TableRowGroup, rows).with_anchor(anchor);
    let table = BoxNode::element(own.table.clone(), vec![group]).with_anchor(TABLE);
    let tree = BoxNode::element(own.body.clone(), vec![table]);
    let refused = layout_part(
        &tree,
        &METRICS,
        &Options::new(own.page.0, own.page.1),
        &Limits::DEFAULT,
        &mut Budget::new(&Limits::DEFAULT),
        &Part {
            table: TABLE,
            rows: ROWS..anchor + 1,
            from: None,
            goes_on: true,
        },
    );
    let refused = refused.map(|laid| laid.whole);
    let row = NotInParts::Row(Some(anchor));
    assert_eq!(refused, Err(Refusal::NotInParts(row)));

    // A table in columns, one that floats, and one that is nowhere.
    let mut apart = plain();
    apart.body.column_count = ColumnCount::Count(2);
    assert_eq!(apart.refused(), NotInParts::Table);
    let mut apart = plain();
    apart.table.float = Float::Left;
    assert_eq!(apart.refused(), NotInParts::Table);
    let mut apart = plain();
    apart.table.display = Display::None;
    assert_eq!(apart.refused(), NotInParts::Table);

    // A box that a row, the footer or what follows would have on a page that is done.
    let in_a_cell = |inside: BoxNode| {
        let cell = BoxNode::element(styled(Display::TableCell), vec![text("c"), inside]);
        row_of(vec![cell])
    };
    let mut rows = count(17);
    rows[9] = in_a_cell(positioned(&|inset| inset.top = zero));
    assert_eq!(doc(rows).refused(), NotInParts::Positioned(Some(50)));
    let mut table = plain();
    let foot = in_a_cell(positioned(&|inset| inset.top = zero));
    table.footer = Some(group_of(Display::TableFooterGroup, vec![foot]));
    assert_eq!(table.refused(), NotInParts::Positioned(Some(50)));
    let mut table = plain();
    table.after = vec![positioned(&|inset| inset.top = zero)];
    assert_eq!(table.refused(), NotInParts::Positioned(Some(50)));
    let mut table = plain();
    let mut fixed = positioned(&|_| {});
    fixed.style.position = Position::Fixed;
    table.after = vec![fixed];
    assert_eq!(table.refused(), NotInParts::Positioned(Some(50)));
    // In its own cell, and out of the top of that by more than a page.
    let mut rows = count(17);
    let far = Inset::Length(LengthPercentage::Px(-70.0));
    let mut high = in_a_cell(positioned(&|inset| inset.top = far));
    if let Content::Children(cells) = &mut high.content {
        cells[0].style.position = Position::Relative;
    }
    rows[9] = high;
    assert_eq!(doc(rows).refused(), NotInParts::Positioned(Some(50)));

    // One at the bottom of what the table is in, and what is as high as that.
    let mut table = plain();
    table.body.position = Position::Relative;
    table.before = vec![positioned(&|inset| inset.bottom = zero)];
    assert_eq!(table.refused(), NotInParts::Height(Some(50)));
    table.before = vec![positioned(&|inset| {
        inset.top = zero;
        inset.bottom = zero;
    })];
    assert_eq!(table.refused(), NotInParts::Height(Some(50)));
    table.before = vec![positioned(&|inset| inset.top = zero)];
    table.is_the_same_in(&STEPS, "at the top of what the table is in");

    // A box that what is beyond is not drawn of, on either axis.
    let mut table = plain();
    table.body.height = Size::Length(LengthPercentage::Px(100.0));
    table.is_the_same_in(&STEPS, "in a box lower than it");
    // One that is higher ends where it does in the whole table's column, which has all of
    // the rows, and is as good as one that says nothing.
    let mut higher = tinted(block());
    higher.height = Size::Length(LengthPercentage::Px(300.0));
    let mut round = table.clone();
    round.body = higher;
    round.under = vec![para("z")];
    round.is_the_same_in(&STEPS, "in a box higher than it");
    // Where a lower one ends is seen by its own ground, and by whatever is after it.
    let mut ground = table.clone();
    ground.body.background_color = tinted(block()).background_color;
    assert_eq!(ground.refused(), NotInParts::Height(None));
    let mut painted = tinted(block());
    painted.height = Size::Length(LengthPercentage::Px(5.0));
    let picture = BoxNode::replaced(block(), Intrinsic::raster(20.0, 10.0));
    for after in [para("z"), BoxNode::element(painted, Vec::new()), picture] {
        let mut table = table.clone();
        table.under = vec![after];
        assert_eq!(table.refused(), NotInParts::Height(None));
    }
    table.body.overflow_y = Overflow::Clip;
    assert_eq!(table.refused(), NotInParts::Clipped);
    table.body.height = Size::Auto;
    table.body.overflow_y = Overflow::Visible;
    table.body.overflow_x = Overflow::Clip;
    assert_eq!(table.refused(), NotInParts::Clipped);
}

/// **What boxes hold past their height goes on from one part to the next** as it does over the
/// pages of the whole table: from a cell, from a box before the table, from another of its
/// own kind, with what floats and what is positioned in it; and under the header, where a
/// page has that again.
#[test]
fn what_is_past_a_box_goes_on_in_the_parts_after_it() {
    let lines = |count: usize| -> String {
        let letters = ('a'..='z').cycle().take(count);
        letters.flat_map(|letter| [letter, ' ']).collect()
    };
    let low = |height: f64, children: Vec<BoxNode>| {
        let mut style = tinted(block());
        style.height = basis(height);
        style.width = basis(20.0);
        BoxNode::element(style, children)
    };
    let row = |cell: Vec<BoxNode>| {
        let cell = BoxNode::element(styled(Display::TableCell), cell);
        row_of(vec![cell, cell_of("n")])
    };
    let mut zero = placed_at(Position::Absolute, None, None, None);
    zero.width = basis(10.0);
    let inner = vec![
        text(&lines(9)),
        BoxNode::element(
            placed_at(Position::Relative, None, None, None),
            vec![
                float_box(Float::Right, 10.0, "F G H I J K"),
                BoxNode::element(zero, vec![text("P Q R")]),
                text(&lines(12)),
            ],
        ),
        low(6.0, vec![text(&lines(26))]),
        para("Z"),
    ];
    let mut rows: Vec<BoxNode> = (0..24).map(|at| row(vec![para(&at.to_string())])).collect();
    rows[2] = row(vec![low(12.0, inner)]);
    rows[9] = row(vec![low(0.0, vec![text(&lines(24))]), para("M")]);
    // One that is higher than a page.
    rows[14] = row(vec![low(18.0, vec![text(&lines(30))]), text(&lines(26))]);
    let mut table = doc(rows);
    table.is_the_same_in(&STEPS, "cells that hold more than their height");
    table.before = vec![low(24.0, vec![text(&lines(40))]), para("B")];
    table.is_the_same_in(&STEPS, "and a box before the table");
    table.after = vec![low(6.0, vec![text(&lines(26))]), para("A")];
    table.is_the_same_in(&STEPS, "and one after it");
    let head = row_of(vec![cell_of("H"), cell_of("I")]);
    table.head = vec![BoxNode::element(
        kept(Display::TableHeaderGroup),
        vec![head],
    )];
    table.page = (100.0, 84.0);
    table.is_the_same_in(&STEPS, "under a header on each page");
}

/// **What a box clips is known in each part that has the box**, whichever page it clips on:
/// that of a header does on the first, and that of a row which is cut on each that it is on.
/// So is where a picture is drawn, which one before the table is on the first.
#[test]
fn a_part_knows_of_the_clips_and_the_pictures_on_the_pages_before_it() {
    let clipping = |anchor: u32, body: &str| {
        let mut style = styled(Display::TableCell);
        style.overflow_x = Overflow::Hidden;
        style.overflow_y = Overflow::Hidden;
        row_of(vec![
            BoxNode::element(style, vec![text(body)]).with_anchor(anchor)
        ])
    };
    let wide = "wider_than_the_page_that_it_is_on";
    let lines = format!("{wide} a b c d e f g h i j k l m n o p q r s t u v w x y z");
    let mut rows = count(3);
    rows.push(clipping(61, &lines));
    rows.extend(count(9));
    let mut table = doc(rows);
    table.page = (40.0, 60.0);
    table.head = vec![group_of(
        Display::TableHeaderGroup,
        vec![clipping(60, wide)],
    )];
    table.before = vec![BoxNode::replaced(block(), Intrinsic::raster(20.0, 10.0)).with_anchor(5)];
    table.is_the_same_in(&STEPS, "cells that clip");
    let whole = table.whole();
    let on: Vec<usize> = (0..whole.pages.len())
        .filter(|page| {
            whole.pages[*page]
                .clips
                .iter()
                .any(|clip| clip.anchor == 61)
        })
        .collect();
    assert!(on.len() > 1, "the row is on pages {on:?}");
    for step in [1, 2, 5] {
        let parts = table.in_parts(step).expect("it can be laid out in parts");
        // A part that has no page of its own yet says nothing.
        let told = parts.known.iter().filter(|(_, known)| !known.is_empty());
        let told: Vec<_> = told.collect();
        assert!(told.len() > 1, "{step} rows a part: {told:?}");
        for (from, known) in told {
            let is_there = *from <= 3;
            assert_eq!(known.contains(&61), is_there, "from row {from}: {known:?}");
            for each in [5, 60] {
                assert!(known.contains(&each), "from row {from}: {known:?}");
            }
        }
    }
}

/// A part is charged for its new boxes by their share of what it spent, less what each of
/// them gives back.
#[test]
fn a_part_is_charged_for_what_is_new_in_it() {
    let limits = Limits {
        max_boxes: 10_240,
        max_break_work: 20_480,
        max_layout_work: 40_960,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&limits);
    budget.spend_layout(1_000).expect("there is as much");
    let before = budget;
    for _ in 0..200 {
        budget.spend_box().expect("there are as many");
    }
    budget.spend_layout(8_000).expect("there is as much");
    // A quarter of it is new: fifty boxes, of which each gives ten of the ten thousand
    // back, and two thousand of the work, of which each gives back forty.
    budget.end_part(&before, 50, 200, 0);
    assert_eq!((budget.boxes(), budget.layout()), (0, 1_000));
    // One that spends more than its boxes give back is charged the rest.
    let before = budget;
    budget.spend_layout(9_000).expect("there is as much");
    budget.end_part(&before, 10, 20, 0);
    assert_eq!(budget.layout(), 1_000 + 4_500 - 400);
    // And one with nothing new in it nothing.
    let before = budget;
    budget.spend_layout(9_000).expect("there is as much");
    budget.end_part(&before, 0, 20, 0);
    assert_eq!(budget.layout(), 5_100);
}

/// Tables of every shape that the numbers of a seed make, in parts and at once.
#[test]
fn any_table_is_the_same_in_parts() {
    for seed in 0..80u64 {
        let mut next = Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let table = any(&mut next);
        let steps = [1 + next.below(3), 4 + next.below(9)];
        table.is_the_same_in(&steps, &format!("the table of {seed}"));
    }
}

/// Numbers that are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, many: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % many as u64) as usize
    }

    fn one_in(&mut self, many: usize) -> bool {
        self.below(many) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

fn words_of(next: &mut Numbers, most: usize) -> String {
    let words = (0..1 + next.below(most)).map(|_| "ab".repeat(1 + next.below(2)));
    words.collect::<Vec<_>>().join(" ")
}

fn pictured(mut style: ComputedStyle) -> ComputedStyle {
    style.background_image = Some(Image::Url(ImageRef {
        href: "picture".to_string(),
        base: None,
    }));
    style
}

fn cell(next: &mut Numbers, columns: usize, rows: usize) -> BoxNode {
    let mut style = styled(Display::TableCell);
    if next.one_in(2) {
        style = bordered(style, next.of(&[1.0, 2.0, 5.0]));
    }
    if next.one_in(4) {
        style.padding = Sides::all(LengthPercentage::Px(1.7));
    }
    style.vertical_align = next.of(&[
        VerticalAlign::Baseline,
        VerticalAlign::Top,
        VerticalAlign::Middle,
        VerticalAlign::Bottom,
    ]);
    if next.one_in(8) {
        style.width = Size::Length(LengthPercentage::Px(33.0));
    }
    let long = if next.one_in(12) { 60 } else { 6 };
    let mut inside = vec![text(&words_of(next, long))];
    if next.one_in(10) {
        inside.insert(0, float_box(Float::Left, 11.0, "F"));
    }
    if next.one_in(10) {
        style.position = Position::Relative;
        let mut placed = block();
        placed.position = Position::Absolute;
        placed.inset.top = Inset::Length(LengthPercentage::Px(next.of(&[0.0, 3.0, 40.0])));
        inside.push(BoxNode::element(placed, vec![text(&words_of(next, 5))]));
    }
    let columns = u32::try_from(columns).expect("few columns");
    BoxNode::element(style, inside).with_span(columns, u32::try_from(rows).expect("few rows"))
}

/// Rows of `columns` columns, of which cells take one or more, and rows of a group too.
fn any_rows(next: &mut Numbers, count: usize, columns: usize, spans: bool) -> Vec<BoxNode> {
    let mut taken = vec![0usize; columns];
    let mut rows = Vec::new();
    for row in 0..count {
        let mut cells = Vec::new();
        let mut at = 0;
        while at < columns {
            if taken[at] > 0 {
                at += 1;
                continue;
            }
            if spans && next.one_in(12) {
                // The rest of the row has no cell.
                break;
            }
            let free = taken[at..].iter().take_while(|rows| **rows == 0).count();
            let across = if next.one_in(5) {
                1 + next.below(free)
            } else {
                1
            };
            let down = match spans && next.one_in(9) {
                true => 1 + next.below((count - row).min(4)),
                false => 1,
            };
            cells.push(cell(next, across, down));
            for rows in &mut taken[at..at + across] {
                *rows = down;
            }
            at += across;
        }
        for rows in &mut taken {
            *rows = rows.saturating_sub(1);
        }
        let mut style = styled(Display::TableRow);
        if next.one_in(4) {
            style.background_color = Color {
                r: 5,
                g: 6,
                b: 7,
                a: 255,
            };
        }
        if next.one_in(6) {
            style = bordered(style, next.of(&[1.0, 4.0]));
        }
        if next.one_in(9) {
            style.height = Size::Length(LengthPercentage::Px(31.0));
        }
        let breaks = [PageBreak::Always, PageBreak::Avoid, PageBreak::Avoid];
        if next.one_in(9) {
            style.page_break_before = next.of(&breaks);
        }
        if next.one_in(9) {
            style.page_break_after = next.of(&breaks);
        }
        rows.push(BoxNode::element(style, cells));
    }
    rows
}

fn any(next: &mut Numbers) -> Doc {
    let columns = 1 + next.below(3);
    let mut table = doc(Vec::new());
    table.page = (
        90.0 + 7.3 * next.below(9) as f64,
        70.0 + 11.7 * next.below(9) as f64,
    );
    if next.one_in(2) {
        table.table.border_collapse = BorderCollapse::Collapse;
    }
    if next.one_in(3) {
        table.table = ComputedStyle {
            border_spacing: BorderSpacing {
                horizontal: 1.3,
                vertical: 2.1,
            },
            ..bordered(table.table, 1.1)
        };
        table.table.width = Size::Length(LengthPercentage::Px(80.0));
    }
    if next.one_in(3) {
        table.body = bordered(block(), 0.7);
    }
    if next.one_in(4) {
        let caption = vec![text(&words_of(next, 9))];
        table.head = vec![BoxNode::element(styled(Display::TableCaption), caption)];
    }
    let end = |next: &mut Numbers, display: Display| {
        let style = match next.one_in(3) {
            true => styled(display),
            false => kept(display),
        };
        let count = 1 + next.below(2);
        BoxNode::element(style, any_rows(next, count, columns, true))
    };
    if next.one_in(2) {
        table.head.push(end(next, Display::TableHeaderGroup));
    }
    if next.one_in(2) {
        table.footer = Some(end(next, Display::TableFooterGroup));
    }
    // The first row has a cell for every column.
    let mut groups = vec![(
        styled(Display::TableRowGroup),
        any_rows(next, 1, columns, false),
    )];
    for _ in 0..1 + next.below(3) {
        let mut style = match next.one_in(3) {
            true => kept(Display::TableRowGroup),
            false => styled(Display::TableRowGroup),
        };
        if next.one_in(4) {
            style = bordered(style, 3.0);
        }
        let count = 1 + next.below(13);
        groups.push((style, any_rows(next, count, columns, true)));
    }
    table.groups = groups;
    for around in [&mut table.before, &mut table.after] {
        for _ in 0..next.below(4) {
            let mut one = para(&words_of(next, 30));
            one.style.margin.top = px(next.of(&[0.0, 4.0, 9.0, -3.0]));
            one.style.margin.bottom = px(next.of(&[0.0, 6.0]));
            around.push(one);
        }
    }
    if next.one_in(4) {
        let float = next.of(&[Float::Left, Float::Right]);
        table.before.push(float_box(float, 22.0, "FG"));
    }
    // Columns are under the caption and over the header.
    let is_caption = |node: &&BoxNode| node.style.display == Display::TableCaption;
    let captions = table.head.iter().take_while(is_caption).count();
    for at in 0..next.below(3) * next.below(2) {
        let mut column = styled(Display::TableColumn);
        if next.one_in(2) {
            column.background_color.a = 90;
        }
        if next.one_in(2) {
            column = pictured(column);
        }
        let column = BoxNode::element(column, Vec::new());
        table.head.insert(captions + at, column);
    }
    for (style, _) in &mut table.groups {
        if next.one_in(4) {
            *style = pictured(style.clone());
        }
    }
    table
}
