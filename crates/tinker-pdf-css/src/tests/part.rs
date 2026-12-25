//! A document that is given in parts ([`crate::part`]): each element has the style that it
//! has in the whole, wherever the parts end, or the question is refused wherever they do.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{sheet, Node};
use crate::cascade::{cascade, Generated, Origin, StyleTree};
use crate::parser::Report;
use crate::part::{Asks, Listed, Passed};
use crate::{Budget, Element, Limits, Refusal, Stylesheet};

/// An element of a table that is given a few rows at a time.
#[derive(Clone, Default)]
struct Part {
    node: Node,
    listed: Listed,
    passed: Option<Passed>,
    /// Who it is in every part.
    name: String,
    /// Which row of the body it is in, and which group of rows.
    row: Option<usize>,
    group: Option<usize>,
}

impl Element for Part {
    fn local_name(&self) -> &str {
        self.node.local_name()
    }
    fn id(&self) -> Option<&str> {
        Element::id(&self.node)
    }
    fn classes(&self) -> &[String] {
        Element::classes(&self.node)
    }
    fn attribute(&self, name: &str) -> Option<&str> {
        self.node.attribute(name)
    }
    fn parent(&self) -> Option<usize> {
        self.node.parent
    }
    fn previous_sibling(&self) -> Option<usize> {
        self.node.previous
    }
    fn next_sibling(&self) -> Option<usize> {
        self.node.next
    }
    fn inline_style(&self) -> Option<&str> {
        self.node.inline_style()
    }
    fn listed(&self) -> Listed {
        self.listed
    }
    fn passed(&self) -> Option<&Passed> {
        self.passed.as_ref()
    }
}

/// How many rows each body has, what is round them, and what a row has besides.
#[derive(Clone)]
struct Table {
    groups: Vec<usize>,
    has_header: bool,
    has_footer: bool,
    style: Option<&'static str>,
}

/// What the rows that are gone left.
struct Gone {
    groups: Passed,
    rows: Passed,
}

impl Table {
    fn rows(&self) -> usize {
        self.groups.iter().sum()
    }

    /// Which group a row is in.
    fn group_of(&self, row: usize) -> usize {
        let mut end = 0;
        let holds = |rows: &usize| {
            end += rows;
            row < end
        };
        self.groups.iter().position(holds).unwrap_or(0)
    }

    /// The elements with the rows from `from` to `to`, and with what is after the table
    /// where `is_last`. Without `gone` it is a document that is there at once.
    fn elements(&self, from: usize, to: usize, is_last: bool, gone: Option<&Gone>) -> Vec<Part> {
        let mut all: Vec<Part> = Vec::new();
        let mut last: BTreeMap<Option<usize>, usize> = BTreeMap::new();
        let mut add = |tag: &str, class: String, name: String, parent: Option<usize>| {
            let at = all.len();
            let previous = last.insert(parent, at);
            if let Some(previous) = previous {
                all[previous].node.next = Some(at);
            }
            all.push(Part {
                node: Node {
                    name: tag.to_owned(),
                    classes: vec![class],
                    parent,
                    previous,
                    ..Node::default()
                },
                name,
                ..Part::default()
            });
            at
        };
        let mut plain =
            |tag: &str, class: &str, name: String, parent| add(tag, class.to_owned(), name, parent);
        let html = plain("html", "", "html".into(), None);
        let body = plain("body", "", "body".into(), Some(html));
        plain("p", "first", "p before".into(), Some(body));
        let table = plain("table", "", "table".into(), Some(body));
        plain("caption", "", "caption".into(), Some(table));
        if self.has_header {
            let head = plain("thead", "", "thead".into(), Some(table));
            let row = plain("tr", "head", "head row".into(), Some(head));
            plain("th", "", "head cell".into(), Some(row));
        }
        let mut members = Vec::new();
        let mut row_at = 0;
        for (group_at, rows) in self.groups.iter().enumerate() {
            let within = row_at..row_at + rows;
            row_at += rows;
            if !within.clone().any(|row| (from..to).contains(&row)) {
                continue;
            }
            let class = ["odd", "even"][group_at % 2];
            let group = plain("tbody", class, format!("group {group_at}"), Some(table));
            members.push((group, None, group_at));
            for row in within.filter(|row| (from..to).contains(row)) {
                let class = ["a", "b", "c", "a", "d"][row % 5];
                let at = plain("tr", class, format!("row {row}"), Some(group));
                members.push((at, Some(row), group_at));
                for cell in 0..2 {
                    let name = format!("row {row} cell {cell}");
                    plain("td", ["k", "l"][cell], name, Some(at));
                }
            }
        }
        if self.has_footer {
            let foot = plain("tfoot", "", "tfoot".into(), Some(table));
            let row = plain("tr", "foot", "foot row".into(), Some(foot));
            plain("td", "", "foot cell".into(), Some(row));
        }
        if is_last {
            plain("p", "last", "p after".into(), Some(body));
        }
        for (at, row, group) in members {
            all[at].row = row;
            all[at].group = Some(group);
            if row.is_some() {
                all[at].node.style = self.style.map(str::to_owned);
            }
        }
        for at in 0..all.len() {
            if let Some(parent) = all[at].node.parent.filter(|_| all[at].node.name == "td") {
                (all[at].row, all[at].group) = (all[parent].row, all[parent].group);
            }
        }
        let Some(gone) = gone else {
            return all;
        };
        all[table].listed = Listed::Followed;
        let (mut is_group_met, mut is_row_met) = (false, false);
        for one in &mut all {
            match one.node.name.as_str() {
                "tbody" => {
                    one.listed = Listed::Settled;
                    if !std::mem::replace(&mut is_group_met, true) && !gone.groups.is_empty() {
                        one.passed = Some(gone.groups.clone());
                    }
                }
                "tr" if one.row.is_some() => {
                    one.listed = Listed::Tentative;
                    if !std::mem::replace(&mut is_row_met, true) && !gone.rows.is_empty() {
                        one.passed = Some(gone.rows.clone());
                    }
                }
                _ => {}
            }
        }
        all
    }
}

/// What each element comes to, by its name.
type Styled = BTreeMap<String, (String, String)>;

fn shown(tree: &StyleTree, at: usize) -> (String, String) {
    let generated: &Generated = &tree.generated[at];
    (format!("{:?}", tree.styles[at]), format!("{generated:?}"))
}

fn styled(
    sheet: &Stylesheet,
    elements: &[Part],
    budget: &mut Budget,
) -> Result<StyleTree, Refusal> {
    let sheets = [(Origin::Author, sheet)];
    cascade(&sheets, elements, &Limits::DEFAULT, budget)
}

fn whole(sheet: &Stylesheet, table: &Table) -> (Styled, Report) {
    let elements = table.elements(0, table.rows(), true, None);
    let mut budget = Budget::new(&Limits::DEFAULT);
    let tree = styled(sheet, &elements, &mut budget).expect("the fixture is under every cap");
    let all = elements.iter().enumerate();
    let all = all.map(|(at, one)| (one.name.clone(), shown(&tree, at)));
    assert!(tree.listed.is_empty());
    (all.collect(), tree.report)
}

/// The same with `step` rows more in each part, of which each leaves `kept` to the next, or
/// all that it has where it is not one that rows are gone after, as every `every`th is.
fn in_parts(
    sheet: &Stylesheet,
    table: &Table,
    (step, kept, every): (usize, usize, usize),
) -> Result<(Styled, Report), Refusal> {
    let asks = Arc::new(Asks::of(&[(Origin::Author, sheet)]));
    let mut gone = Gone {
        groups: Passed::new(&asks),
        rows: Passed::new(&asks),
    };
    let mut out = Styled::new();
    let mut report = Report::default();
    let mut budget = Budget::new(&Limits::DEFAULT);
    let (mut from, mut to) = (0, 0);
    for part in 1.. {
        to = (to + step).min(table.rows());
        let is_last = to == table.rows();
        let elements = table.elements(from, to, is_last, Some(&gone));
        let before = budget;
        let mut tree = styled(sheet, &elements, &mut budget)?;
        let next = match is_last {
            true => to,
            false if part % every != 0 => from,
            false => to.saturating_sub(kept.max(1)).max(from),
        };
        let mut told = BTreeMap::new();
        for (at, one) in elements.iter().enumerate() {
            // The last row there is may be the last of all, or not.
            let is_known = is_last || one.row.is_none_or(|row| row + 1 < to);
            if is_known {
                let had = out.insert(one.name.clone(), shown(&tree, at));
                let is_as_it_was = had.is_none_or(|had| had == out[&one.name]);
                assert!(is_as_it_was, "{} is not what it was", one.name);
            }
            told.insert(at, (one.row, one.group));
        }
        for (at, one) in std::mem::take(&mut tree.listed) {
            let is_done = match told[&at] {
                (Some(row), _) => row < next,
                (None, group) => is_last || group < Some(table.group_of(next)),
            };
            if is_done {
                report.absorb(one);
            }
        }
        if is_last {
            report.absorb(tree.report);
            return Ok((out, report));
        }
        let goes_on = table.group_of(next);
        let mut has_new = false;
        for (at, one) in elements.iter().enumerate() {
            match (one.listed, one.row, one.group) {
                (Listed::Tentative, Some(row), Some(group)) if row < next => {
                    if group == goes_on {
                        gone.rows.pass(&elements, &tree, at, &mut budget)?;
                    }
                }
                (Listed::Settled, _, Some(group)) if group < goes_on => {
                    gone.groups.pass(&elements, &tree, at, &mut budget)?;
                    gone.rows = Passed::new(&asks);
                    has_new = true;
                }
                _ => {}
            }
        }
        let find = |name: String| elements.iter().position(|one| one.name == name);
        if let Some(at) = find(format!("group {goes_on}")).filter(|_| has_new) {
            gone.groups
                .goes_on_at(&elements, &mut tree, at, &mut budget)?;
        }
        if let Some(at) = find(format!("row {next}")).filter(|_| !gone.rows.is_empty()) {
            gone.rows
                .goes_on_at(&elements, &mut tree, at, &mut budget)?;
        }
        budget.end_part(&before, elements.len(), elements.len());
        from = next;
    }
    unreachable!("the last part returns")
}

/// Its lists in the order of their names.
fn sorted(mut report: Report) -> Report {
    crate::sort::by_key(&mut report.unsupported, |(name, _)| *name);
    crate::sort::by_key(&mut report.unknown, |(name, _)| name.clone());
    crate::sort::by_key(&mut report.warnings, |(warning, _)| format!("{warning:?}"));
    report
}

fn tables() -> Vec<Table> {
    let mut all = Vec::new();
    for groups in [vec![1], vec![9], vec![4, 1, 7], vec![2, 3, 1, 2]] {
        for (has_header, has_footer) in [(false, false), (true, false), (true, true)] {
            all.push(Table {
                groups: groups.clone(),
                has_header,
                has_footer,
                style: None,
            });
        }
    }
    all
}

/// Holds what a sheet makes of a table in parts to what it makes of it at once. Returns
/// what refused it: in every part, or in none.
fn is_the_same(source: &str, table: &Table) -> Option<Refusal> {
    let sheet = sheet(source);
    let mut refused = None;
    let mut count = 0;
    let cuts = [
        (1, 1, 1),
        (1, 3, 1),
        (1, 1, 2),
        (1, 2, 3),
        (2, 1, 1),
        (2, 2, 2),
        (3, 2, 1),
        (4, 1, 1),
        (5, 4, 1),
        (50, 1, 1),
    ];
    for cut in cuts {
        let what = format!("{source}, {:?}, {cut:?}", table.groups);
        match in_parts(&sheet, table, cut) {
            Ok((parts, report)) => {
                let (whole, all) = whole(&sheet, table);
                for (name, style) in &whole {
                    assert!(Some(style) == parts.get(name), "{name} of {what}");
                }
                assert_eq!(whole.len(), parts.len());
                assert_eq!(sorted(report), sorted(all), "{what}");
            }
            Err(refusal @ Refusal::StillToCome { .. }) => {
                refused = Some(refusal);
                count += 1;
            }
            Err(refusal) => panic!("{what}: {refusal}"),
        }
    }
    assert!(
        count == 0 || count == cuts.len(),
        "{source} is refused in some parts"
    );
    refused
}

/// What a selector asks about siblings that are gone is answered from what they were.
#[test]
fn what_is_gone_answers_as_it_would_there() {
    for asked in [
        "tr",
        "table > tbody > tr > td",
        "tr:first-child",
        "tr:last-child",
        "tr:only-child",
        "tr:not(:last-child) td",
        "tr:nth-child(2n)",
        "tr:nth-child(-n+3)",
        "tr:nth-child(3)",
        "tr:nth-child(odd of .a, .c)",
        "tr:nth-child(2n+1 of .a + .b)",
        "tr:nth-of-type(3n+1) td",
        "tr:first-of-type",
        "tr:last-of-type",
        "tr + tr",
        "tr.a + tr.b > td",
        "tr.a + tr + tr",
        "tr.b ~ tr",
        "tr.b ~ tr.d td.l",
        "tr:first-child ~ tr:nth-child(5n)",
        "tbody.even tr.c + tr:not(.d ~ tr)",
        "tbody:first-child",
        "tbody:first-of-type tr:first-child",
        "tbody:nth-child(even)",
        "tbody:nth-of-type(2n) tr:nth-child(2)",
        "tbody + tbody",
        "tbody.odd + tbody.even tr",
        "tbody.even ~ tbody",
        "caption + tbody",
        "thead ~ tbody tr:first-child",
        "thead + tbody.odd",
        "tr:has(td.l)",
        "tr:has(> .none)",
        "tbody + tfoot",
        "tbody ~ tfoot td",
        "table > tbody + tfoot",
        "caption ~ tfoot",
        "p ~ tfoot",
        "tr + tfoot",
        "tfoot:first-of-type",
        "tfoot:last-child",
        "tfoot:nth-last-child(1)",
        "tfoot:nth-of-type(1)",
        "tfoot:nth-child(2 of .none.such, thead)",
        "thead:last-of-type",
        "thead:last-child",
        "caption:only-of-type",
        "caption:has(+ thead)",
        "body:has(p.first)",
        "body:has(table caption)",
        "p + p",
        "table + p",
        "table ~ p:nth-child(3)",
        "p:last-child",
        "p:nth-of-type(2)",
    ] {
        for table in tables() {
            let source = format!("{asked} {{ letter-spacing: 3px; float: sideways }}");
            // `:has()` of what comes later is for a table that has it.
            if asked.contains("(+ thead)") && !table.has_header {
                continue;
            }
            assert_eq!(is_the_same(&source, &table), None, "{asked}");
        }
    }
}

/// And what it asks about those that are to come is refused, whatever the parts are.
#[test]
fn what_is_still_to_come_is_refused_wherever_a_part_ends() {
    let table = Table {
        groups: vec![4, 1, 7],
        has_header: true,
        has_footer: true,
        style: None,
    };
    let bare = Table {
        has_footer: false,
        ..table.clone()
    };
    for (table, asked, what) in [
        (&table, "tr:nth-last-child(2)", ":nth-last-child()"),
        (&table, "tr:nth-last-of-type(n+3)", ":nth-last-of-type()"),
        (&table, "tr:nth-last-child(1 of .a)", ":nth-last-child(of)"),
        (&table, "tbody:nth-last-child(2)", ":nth-last-child()"),
        (&table, "thead:nth-last-child(3)", ":nth-last-child()"),
        (&bare, "tbody:last-child", ":last-child"),
        (&bare, "tbody:only-of-type", ":last-of-type"),
        (&table, "tbody:last-of-type", ":last-of-type"),
        (&table, "table:last-child", ":last-child"),
        (&table, "p:last-of-type", ":last-of-type"),
        (&table, "tfoot:nth-child(3)", ":nth-child()"),
        (
            &table,
            "tfoot:nth-child(1 of tbody.odd, tfoot)",
            ":nth-child(of)",
        ),
        (&table, "tbody.odd + tfoot", "+"),
        (&table, "tbody.odd ~ tfoot", "~"),
        (&table, "tr:has(+ tr.c)", ":has()"),
        (&table, "tbody:has(.a)", ":has()"),
        (&table, "table:has(tr.c)", ":has()"),
        (&table, "body:has(.last)", ":has()"),
        (&table, "p.first:has(~ .last)", ":has()"),
    ] {
        let source = format!("{asked} {{ letter-spacing: 3px }}");
        match is_the_same(&source, table) {
            Some(Refusal::StillToCome { asked, .. }) => assert_eq!(asked, what, "{source}"),
            other => panic!("{source}: {other:?}"),
        }
    }
    // Of a table with a footer the answer is there.
    assert_eq!(
        is_the_same("tbody:last-child { letter-spacing: 3px }", &table),
        None
    );
}

/// The counters go on from what they were after the rows that are gone, and so do the
/// quotes.
#[test]
fn counters_go_on_after_what_is_gone() {
    let source = "
        body { counter-reset: row 5 }
        tbody { counter-reset: own; counter-increment: group }
        tr { counter-increment: row own 2 }
        td.k::before { content: counter(group) '.' counter(own) ' of ' counter(row) }
        td.l { counter-increment: deep }
        td.l::after { content: counters(deep, '/') }
        tr.c { counter-set: row 40 }
        tr.d { display: none }
        tfoot { counter-reset: own 3 }
        tfoot td::before { content: counter(own) }
        p.last::before { content: counter(row) ' ' counter(group, upper-roman) }
    ";
    let quoted = "
        body { quotes: 'a' 'z' 'b' 'y' 'c' 'x' }
        tr.b td.k::before { content: open-quote }
        tr.d td.k::before { content: close-quote }
        p.last::before { content: open-quote no-close-quote close-quote }
    ";
    for table in tables() {
        assert_eq!(is_the_same(source, &table), None);
        assert_eq!(is_the_same(quoted, &table), None);
    }
}

/// A footer that every page has reads the same on each, so what rows count is not known in
/// it.
#[test]
fn a_footer_does_not_read_what_the_rows_count() {
    let table = Table {
        groups: vec![3, 4],
        has_header: true,
        has_footer: true,
        style: None,
    };
    for source in [
        "body { counter-reset: row } tr { counter-increment: row }
         tfoot td::before { content: counter(row) }",
        "tbody { counter-reset: own } tfoot td::after { content: counters(own, '.') }",
        "body { quotes: 'a' 'b' 'c' 'd' } td.k::before { content: open-quote }
         tfoot td::after { content: close-quote }",
        "tr { counter-increment: list-item }
         body { counter-reset: list-item } tfoot td { display: list-item }",
    ] {
        let refused = is_the_same(source, &table);
        assert!(
            matches!(refused, Some(Refusal::StillToCome { asked, .. }) if asked == "counter()"),
            "{source}: {refused:?}"
        );
    }
}

/// What is not honoured is told of once for each element, whatever parts have it again,
/// and of what paints under something in a translucent element though the rows are gone.
#[test]
fn each_element_is_told_of_once() {
    let table = Table {
        groups: vec![4, 3],
        has_header: true,
        has_footer: true,
        style: Some("float: sideways; no-such: 1; letter-spacing"),
    };
    let source = "table { opacity: 0.5 } tr.b { background-color: red } td { colour: blue }
        tr.b td { writing-mode: vertical-rl } tbody { break-inside: nowhere }";
    assert_eq!(is_the_same(source, &table), None);
    let (_, report) = whole(&sheet(source), &table);
    let count = |name: &str| {
        let of_it = report.unsupported.iter().find(|(one, _)| *one == name);
        of_it.map(|(_, count)| *count)
    };
    assert_eq!(count("opacity"), Some(1), "of the table");
    let unknown: usize = report.unknown.iter().map(|one| one.1).sum();
    assert_eq!(
        unknown,
        7 + 15,
        "one of each row, and of each cell that is a `td`"
    );
}

/// What the rows that are gone leave does not grow with them, and neither does what a part
/// costs.
#[test]
fn what_is_gone_is_as_large_whatever_it_was() {
    let sheet = sheet("tr:nth-child(2n) + tr.a { letter-spacing: 2px } tr { counter-reset: x }");
    let sized = |rows: usize| {
        let table = Table {
            groups: vec![rows],
            has_header: false,
            has_footer: false,
            style: None,
        };
        let asks = Arc::new(Asks::of(&[(Origin::Author, &sheet)]));
        let mut gone = Passed::new(&asks);
        let elements = table.elements(0, rows, false, None);
        let mut budget = Budget::new(&Limits::DEFAULT);
        let mut tree = styled(&sheet, &elements, &mut budget).expect("a short sheet");
        for (at, one) in elements.iter().enumerate() {
            if one.row.is_some_and(|row| row + 1 < rows) && one.node.name == "tr" {
                gone.pass(&elements, &tree, at, &mut budget)
                    .expect("under every cap");
            }
        }
        let last = elements.iter().rposition(|one| one.node.name == "tr");
        gone.goes_on_at(&elements, &mut tree, last.expect("a row"), &mut budget)
            .expect("under every cap");
        // How many digits the counts have is all that is not the same.
        let digits = (rows - 1).to_string().len() * 2;
        format!("{gone:?}").len() - digits
    };
    assert_eq!(sized(100), sized(300));
}

/// A part is charged for what it is the first to have, and what is given makes up for what
/// it costs, but for no more than was spent.
#[test]
fn a_part_costs_what_is_new_in_it() {
    let limits = Limits {
        max_matches: 10_240,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&limits);
    let spend = |budget: &mut Budget, count: usize| {
        for _ in 0..count {
            budget.spend_match().expect("under the cap");
        }
    };
    spend(&mut budget, 1000);
    let before = budget;
    spend(&mut budget, 900);
    budget.end_part(&before, 20, 60);
    assert_eq!(budget.matches(), 1000 + 300 - 20 * 10);
    let before = budget;
    budget.end_part(&before, 1000, 1000);
    assert_eq!(budget.matches(), 0);
}
