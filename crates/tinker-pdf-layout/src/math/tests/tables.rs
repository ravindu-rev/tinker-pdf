//! Tables in formulas: MathML Core 3.5.

use super::*;

/// The style MathML Core's sheet gives an `mtd`, at the tests' size: half an
/// `ex`, which is a quarter of an em, over and under its content, and four
/// tenths of an em beside it.
fn cell_style() -> ComputedStyle {
    let mut style = style();
    style.display = Display::TableCell;
    style.text_align = TextAlign::Center;
    for (side, of) in [
        (Side::Top, 4.5),
        (Side::Right, 7.2),
        (Side::Bottom, 4.5),
        (Side::Left, 7.2),
    ] {
        style.padding.set(side, px(of));
    }
    style
}

/// An `mtd` round its anonymous row.
fn cell(children: Vec<MathNode>) -> BoxNode {
    let style = cell_style();
    let row = styled(anonymous(&style), "mrow", &[], children);
    BoxNode::element(style, vec![BoxNode::math(row)])
}

/// An `mtable` in `style`.
fn table(mut style: ComputedStyle, rows: Vec<Vec<BoxNode>>) -> MathChild {
    style.display = Display::Table;
    let mut row = self::style();
    row.display = Display::TableRow;
    let rows = rows
        .into_iter()
        .map(|cells| BoxNode::element(row.clone(), cells))
        .collect();
    MathChild::Box {
        node: Box::new(BoxNode::element(style, rows)),
        space_like: false,
        centred: true,
    }
}

/// A formula in a line of its own round children of either kind.
fn holding(children: Vec<MathChild>) -> BoxNode {
    let mut style = style();
    style.display = Display::InlineMath;
    BoxNode::math(MathNode::new(MathElement::Math, style, children))
}

fn digits(text: &str) -> MathNode {
    token("mn", &[], text)
}

/// Two columns as wide as the widest entry of each and its padding, two rows
/// whose entries share a baseline, each entry in the middle of its column, and
/// the middle of it all four eighteenths of an em above the formula's baseline.
#[test]
fn a_table_stands_by_its_middle_on_the_math_axis() {
    let rows = || {
        vec![
            vec![cell(vec![digits("1")]), cell(vec![digits("22")])],
            vec![cell(vec![digits("g")]), cell(vec![digits("3")])],
        ]
    };
    let shown = laid(&holding(vec![
        digits("7").into(),
        table(style(), rows()),
        digits("8").into(),
    ]));
    // Digits reach 12.6 up, and the `g` nine up and 3.6 down: the first row is
    // 21.6 tall and the second 25.2, and half of the two is 23.4.
    let base = 23.4 + 4.0;
    let (first, second) = (4.5 + 12.6, 21.6 + 4.5 + 12.6);
    // The columns are 18 and 36 wide and 14.4 of padding.
    let (left, right) = (18.0 + 7.2, 18.0 + 32.4 + 7.2);
    assert_runs(
        &shown,
        &[
            ("7", 0.0, base),
            ("1", left, first),
            ("22", right, first),
            ("g", left, second),
            ("3", right + 9.0, second),
            ("8", 18.0 + 32.4 + 50.4, base),
        ],
    );
    assert!(shown.warnings.is_empty(), "{:?}", shown.warnings);

    // Its margins are round it and move nothing in it from the axis.
    let mut apart = style();
    for (side, of) in [(Side::Top, 30.0), (Side::Bottom, 2.0), (Side::Left, 3.0)] {
        apart.margin.set(side, MarginValue::Length(px(of)));
    }
    let shown = laid(&holding(vec![
        digits("7").into(),
        table(apart, vec![vec![cell(vec![digits("1")])]]),
    ]));
    let base = 30.0 + 10.8 + 4.0;
    assert_runs(
        &shown,
        &[("7", 0.0, base), ("1", 18.0 + 3.0 + 7.2, 30.0 + 17.1)],
    );
}

/// What stands beside a table is stretched to it, evenly about the axis its
/// middle is on, and an operator that is all an entry holds is spaced by
/// nothing and is no taller than itself.
#[test]
fn a_fence_covers_the_table_it_is_round() {
    let entry = |text: &str| vec![cell(vec![token("mo", &[], text)])];
    let shown = laid(&holding(vec![
        token("mo", &[], "(").into(),
        table(style(), vec![entry("+"), entry("+")]),
    ]));
    // Each row is a plus, ten and eight tenths up and 1.8 above the baseline,
    // and nine of padding: 18 tall, and the table 36, which the first glyphs
    // that reach it are.
    let parts = |run: &TextRun| match &run.math {
        Some(MathRun::Grown {
            ascent, descent, ..
        }) => Some(ascent + descent),
        _ => None,
    };
    let fence = parts(&shown.pages[0].runs[0]).expect("the fence is assembled");
    assert!((36.0..36.0 + 8.0).contains(&fence), "{fence} tall");
    let found: Vec<(&str, f64)> = runs(&shown).iter().map(|run| (run.0, run.1)).collect();
    // The fence is as wide as its parts, which are nineteen wide.
    assert_eq!(found[1..], [("+", 19.0 + 7.2), ("+", 19.0 + 7.2)]);
}

/// A percentage on a box in a formula is of nothing: neither a width, nor a
/// margin or a padding.
#[test]
fn a_percentage_on_a_table_in_a_formula_is_of_nothing() {
    let shown = |style: ComputedStyle| {
        let rows = vec![vec![cell(vec![digits("1")]), cell(vec![digits("2")])]];
        laid(&holding(vec![table(style, rows), digits("3").into()]))
    };
    let mut relative = style();
    let percent = LengthPercentage::Percent(50.0);
    relative.width = Size::Length(percent);
    relative.min_width = MinSize::Length(percent);
    relative.max_width = MaxSize::Length(percent);
    relative.padding = Sides::all(percent);
    relative.margin = Sides::all(MarginValue::Length(percent));
    assert_eq!(runs(&shown(relative)), runs(&shown(style())));
}

/// A table in a table's entry is laid out once, however many are round it: a
/// formula is kept while the boxes round it are measured, so a nest costs what
/// is in it, where a nest of any other boxes that shrink to fit costs three
/// times as much a level. One past the cap on a box tree's depth is refused by
/// name.
#[test]
fn a_nest_of_tables_costs_what_is_in_it() {
    let nested = |levels: usize| {
        let mut inner: MathChild = digits("1").into();
        for _ in 0..levels {
            let style = cell_style();
            let mrow = MathElement::read("mrow", |_| None, "", None);
            let row = MathNode::new(mrow, anonymous(&style), vec![inner]);
            let entry = BoxNode::element(style, vec![BoxNode::math(row)]);
            inner = table(self::style(), vec![vec![entry]]);
        }
        let mut budget = Budget::new(&Limits::DEFAULT);
        let shown = layout_with(
            &holding(vec![inner]),
            &Face,
            &Options::new(4000.0, 6000.0),
            &Limits::DEFAULT,
            &mut budget,
        );
        shown.map(|_| budget.boxes())
    };
    // The stack that a thread has where nobody asks for more, and twice of it for
    // an unoptimised build's larger frames.
    let stack = if cfg!(debug_assertions) { 4 } else { 2 } << 20;
    let deep = std::thread::Builder::new().stack_size(stack);
    std::thread::scope(|scope| {
        let work = move || {
            let boxes = [5, 10, 20].map(|levels| nested(levels).expect("a nest lays out"));
            assert_eq!(boxes[2] - boxes[1], 2 * (boxes[1] - boxes[0]));
            let past = nested(crate::limits::MAX_BOX_DEPTH);
            assert!(matches!(past, Err(Refusal::TooDeep { .. })), "{past:?}");
        };
        let ran = deep.spawn_scoped(scope, work).expect("a thread");
        ran.join().expect("the nests are laid out or refused");
    });
}
