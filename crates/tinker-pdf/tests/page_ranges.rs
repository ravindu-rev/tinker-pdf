//! Lists of pages, as a person writes them, and the order of a stack of
//! two-sided sheets scanned a side at a time (`tinker_pdf::page_ranges`).

use tinker_pdf::page_ranges::{
    BackOrder, DuplexScan, PageNumber, PageRangeError, PageRangeProblem, PageRanges, UnevenSides,
};
use tinker_pdf::pagination::{PageSet, Parity};

/// The pages `list` names of a document of `count`, by their numbers.
fn numbers(list: &str, count: u32) -> Vec<u32> {
    let list = PageRanges::parse(list).unwrap_or_else(|error| panic!("{list}: {error}"));
    list.pages(count).into_iter().map(|page| page + 1).collect()
}

/// What is wrong with `list`, for a document of `count` pages where it is a
/// list at all, as the item it says and the problem.
fn refused(list: &str, count: u32) -> (String, PageRangeProblem) {
    let read = PageRanges::parse(list).and_then(|list| list.check(count));
    let PageRangeError { item, problem } = read.expect_err(list);
    (item, problem)
}

/// Every form of a list, with the pages it names of documents of several
/// lengths, in order (ED-11's exit): a page, a range, the last page, a page
/// counted from the end, one side, what is left out, and those together; and
/// each form that is none, with what is wrong with it.
#[test]
fn every_form_of_the_grammar() {
    let named: [(&str, u32, &[u32]); 47] = [
        // A page and a range.
        ("4", 9, &[4]),
        ("9", 9, &[9]),
        ("2-5", 9, &[2, 3, 4, 5]),
        ("3-3", 9, &[3]),
        // Several, in the order they are given and as often.
        ("5-6,1,2-4", 9, &[5, 6, 1, 2, 3, 4]),
        ("2,2,1-3", 9, &[2, 2, 1, 2, 3]),
        // The last page, and those counted from the end.
        ("last", 9, &[9]),
        ("1last", 9, &[9]),
        ("2last", 9, &[8]),
        ("9last", 9, &[1]),
        ("7-last", 9, &[7, 8, 9]),
        ("1-2last", 5, &[1, 2, 3, 4]),
        ("3last-last", 9, &[7, 8, 9]),
        ("4last-3last", 9, &[6, 7]),
        // One side, of every page and of a range.
        ("odd", 5, &[1, 3, 5]),
        ("even", 5, &[2, 4]),
        ("odd 4-9", 9, &[5, 7, 9]),
        ("even 4-9", 9, &[4, 6, 8]),
        ("odd 6-last", 9, &[7, 9]),
        ("even 3last-last", 9, &[8]),
        ("odd 4", 9, &[]),
        ("even last,odd last", 8, &[8]),
        // What is left out, of every page where nothing is named, and
        // wherever in the list it stands.
        ("not 4", 6, &[1, 2, 3, 5, 6]),
        ("not 2-4", 6, &[1, 5, 6]),
        ("not last", 4, &[1, 2, 3]),
        ("not 2last", 4, &[1, 2, 4]),
        ("not odd", 5, &[2, 4]),
        ("not even 1-4", 6, &[1, 3, 5, 6]),
        ("not 1,not last", 5, &[2, 3, 4]),
        ("1-6,not 4", 9, &[1, 2, 3, 5, 6]),
        ("not 4,1-6", 9, &[1, 2, 3, 5, 6]),
        ("1-9,not even,not last", 9, &[1, 3, 5, 7]),
        ("5,1-3,not 1,1", 9, &[5, 2, 3]),
        ("1-3,not 7", 9, &[1, 2, 3]),
        // What the document does not have is passed over.
        ("7-9,1", 3, &[1]),
        ("2-4000000000", 3, &[2, 3]),
        ("4294967295", 3, &[]),
        ("5last-last", 3, &[1, 2, 3]),
        ("5last", 3, &[]),
        ("5-2last", 4, &[]),
        ("last", 0, &[]),
        ("not 1", 0, &[]),
        // White space between two parts, capitals, a sign and zeros.
        (" 1 - 3 ,\t5", 9, &[1, 2, 3, 5]),
        ("not4-6,notlast,1-last", 9, &[1, 2, 3, 7, 8]),
        ("odd3 -2 last", 9, &[3, 5, 7]),
        ("NOT Odd 1-3, 1-4", 9, &[2, 4]),
        ("+2-0004", 9, &[2, 3, 4]),
    ];
    for (list, count, pages) in named {
        assert_eq!(numbers(list, count), pages, "`{list}` of {count}");
    }

    let none = [
        ("", "", PageRangeProblem::NotPages),
        ("1,,2", "", PageRangeProblem::NotPages),
        ("1,2,", "", PageRangeProblem::NotPages),
        ("one", "one", PageRangeProblem::NotPages),
        ("1, two ", "two", PageRangeProblem::NotPages),
        ("1-2-3", "1-2-3", PageRangeProblem::NotPages),
        ("-3", "-3", PageRangeProblem::NotPages),
        ("3-", "3-", PageRangeProblem::NotPages),
        ("1 2", "1 2", PageRangeProblem::NotPages),
        ("1;2", "1;2", PageRangeProblem::NotPages),
        ("1.5", "1.5", PageRangeProblem::NotPages),
        ("+", "+", PageRangeProblem::NotPages),
        ("+last", "+last", PageRangeProblem::NotPages),
        ("4294967296", "4294967296", PageRangeProblem::NotPages),
        ("last2", "last2", PageRangeProblem::NotPages),
        ("lastly", "lastly", PageRangeProblem::NotPages),
        ("la", "la", PageRangeProblem::NotPages),
        ("not", "not", PageRangeProblem::NotPages),
        ("not not 1", "not not 1", PageRangeProblem::NotPages),
        ("odd even", "odd even", PageRangeProblem::NotPages),
        ("even odd", "even odd", PageRangeProblem::NotPages),
        ("odd not 3", "odd not 3", PageRangeProblem::NotPages),
        ("3-odd", "3-odd", PageRangeProblem::NotPages),
        ("٣", "٣", PageRangeProblem::NotPages),
        ("é", "é", PageRangeProblem::NotPages),
        ("0", "0", PageRangeProblem::Zero),
        ("0-2", "0-2", PageRangeProblem::Zero),
        ("2-0", "2-0", PageRangeProblem::Zero),
        ("0last", "0last", PageRangeProblem::Zero),
        ("not odd 0-3", "not odd 0-3", PageRangeProblem::Zero),
        ("0x", "0x", PageRangeProblem::NotPages),
        ("3-1", "3-1", PageRangeProblem::Backwards),
        ("1,not 3-1", "not 3-1", PageRangeProblem::Backwards),
        ("last-2last", "last-2last", PageRangeProblem::Backwards),
        ("last-1", "last-1", PageRangeProblem::TowardsTheStart),
        ("3last-7", "3last-7", PageRangeProblem::TowardsTheStart),
    ];
    for (list, item, problem) in none {
        let error = PageRanges::parse(list).expect_err(list);
        let item = item.to_string();
        assert_eq!(error, PageRangeError { item, problem }, "`{list}`");
    }
}

/// A list that is held to a document names pages it has: each it numbers, in
/// ranges that run forwards in it, and a page for each item that names any.
#[test]
fn a_list_held_to_a_document_names_pages_it_has() {
    let start = PageNumber::FromStart;
    let end = PageNumber::FromEnd;
    let count = 6;
    let no_page = |page| PageRangeProblem::NoPage { page, count };
    for (list, item, problem) in [
        ("1,7", "7", no_page(start(7))),
        ("2-7", "2-7", no_page(start(7))),
        ("8-9,7", "8-9", no_page(start(9))),
        ("8-last", "8-last", no_page(start(8))),
        ("7last-last", "7last-last", no_page(end(7))),
        ("1-9last", "1-9last", no_page(end(9))),
        ("1 - 3, not   odd 7", "not odd 7", no_page(start(7))),
        ("5-3last", "5-3last", PageRangeProblem::Crossed { count }),
        ("odd 4", "odd 4", PageRangeProblem::Empty { count }),
        ("4,1-2,not 1,1-1", "1", PageRangeProblem::Empty { count }),
        (
            "not odd,not even",
            "1-last",
            PageRangeProblem::Empty { count },
        ),
    ] {
        assert_eq!(refused(list, count), (item.to_string(), problem), "{list}");
    }
    for list in [
        "1-6",
        "6last,last",
        "4-3last",
        "odd,even",
        "not 1-5",
        "not 6",
    ] {
        let list = PageRanges::parse(list).expect(list);
        assert_eq!(list.check(count), Ok(()), "{list}");
        assert!(list.items(count).iter().all(|item| !item.is_empty()));
    }

    let says = |list: &str, count: u32| {
        let read = PageRanges::parse(list).and_then(|list| list.check(count));
        read.expect_err(list).to_string()
    };
    assert_eq!(says("2-7", 6), "`2-7`: a document of 6 pages has no page 7");
    let one = "`3last`: a document of 1 page has no page 3last";
    assert_eq!(says("3last", 1), one);
    let crossed = "`5-3last` runs backwards in a document of 6 pages";
    assert_eq!(says("5-3last", 6), crossed);
    let empty = "`odd 4` comes to no page of a document of 6 pages";
    assert_eq!(says("odd 4", 6), empty);
    assert_eq!(says("a", 6), "`a` is not a page or a range");
    assert_eq!(says("0", 6), "pages are numbered from 1");
    assert_eq!(says("3-1", 6), "`3-1` runs backwards");
    let start = "`last-1` goes from a page counted from the end to one counted from the start; \
                 the page before the last is `2last`";
    assert_eq!(says("last-1", 6), start);
}

/// Each item of a list has its pages by itself, less what the list leaves out,
/// and a list that says one run says which.
#[test]
fn a_list_is_known_by_its_items() {
    let read = |list: &str| PageRanges::parse(list).expect(list);
    let items = read("1-3,odd 4-last,2,not 1").items(8);
    assert_eq!(items, [vec![1, 2], vec![4, 6], vec![1]]);
    assert_eq!(read("not 2").items(3), [[0, 2]]);
    assert_eq!(PageRanges::default().items(3), [[0, 1, 2]]);
    assert_eq!(PageRanges::default().pages(3), [0, 1, 2]);

    let run = |first, last, parity| {
        Some(PageSet {
            first,
            last,
            parity,
        })
    };
    for (list, set) in [
        ("4", run(3, Some(3), Parity::All)),
        ("2-5", run(1, Some(4), Parity::All)),
        ("3-last", run(2, None, Parity::All)),
        ("3-1last", run(2, None, Parity::All)),
        ("last", run(8, None, Parity::All)),
        ("3-2last", run(2, Some(7), Parity::All)),
        ("4last-last", run(5, None, Parity::All)),
        ("odd", run(0, None, Parity::Odd)),
        ("even 2-7", run(1, Some(6), Parity::Even)),
        ("2-20", run(1, Some(8), Parity::All)),
        ("10-20", None),
        ("1,2", None),
        ("1-5,not 2", None),
        ("not 2", None),
    ] {
        let list = read(list);
        assert_eq!(list.run(9), set, "{list}");
        if let Some(set) = set {
            assert_eq!(set.of(9).collect::<Vec<u32>>(), list.pages(9), "{list}");
        }
    }
    assert_eq!(PageRanges::default().run(9), None, "nothing is said");
    for (page, list) in [
        (PageNumber::FromStart(7), "7"),
        (PageNumber::FromEnd(1), "last"),
        (PageNumber::FromEnd(3), "3last"),
    ] {
        assert_eq!(PageRanges::from(page), read(list));
    }
}

/// A list is written as it is read: what it names, in its order, and after it
/// what it leaves out.
#[test]
fn a_list_is_written_as_it_is_read() {
    for (list, written) in [
        ("1-3, 8 ,LAST", "1-3,8,last"),
        ("+01-003", "1-3"),
        ("4-4,2last-2last,1last", "4,2last,last"),
        (
            "not4,odd3-last,even,2last-1last",
            "odd 3-last,even,2last-last,not 4",
        ),
        ("not odd,not last", "not odd,not last"),
        ("odd 1-last", "odd"),
        ("1-last", "1-last"),
    ] {
        let read = PageRanges::parse(list).expect(list);
        assert_eq!(read.to_string(), written, "{list}");
        assert_eq!(PageRanges::parse(written), Ok(read), "{list}");
    }
    assert_eq!(PageRanges::default().to_string(), "1-last");
}

/// A list of numbers and ranges of numbers names just the pages counting them
/// out names, however its numbers are written, and one that a count cannot be
/// made of is no list: over every text of up to six of the characters such a
/// list has.
#[test]
fn numbers_and_ranges_of_them_are_counted_out() {
    /// What such a list says, read without the grammar: each item one number
    /// or two with a hyphen between them.
    fn counted(list: &str, count: u32) -> Option<Vec<u32>> {
        let number = |text: &str| text.trim().parse::<u32>().ok()?.checked_sub(1);
        let mut pages = Vec::new();
        for item in list.split(',') {
            let (first, last) = item.split_once('-').unwrap_or((item, item));
            let (first, last) = (number(first)?, number(last)?);
            if first > last {
                return None;
            }
            pages.extend((first..=last).take_while(|page| *page < count));
        }
        Some(pages)
    }
    let characters = ['0', '1', '4', ',', '-', '+', ' '];
    let mut lists = vec![String::new()];
    let mut from = 0;
    for _ in 0..6 {
        let to = lists.len();
        for list in from..to {
            for character in characters {
                lists.push(format!("{}{character}", lists[list]));
            }
        }
        from = to;
    }
    let (mut read, mut refused) = (0, 0);
    for list in &lists {
        let pages = PageRanges::parse(list).ok().map(|list| list.pages(12));
        assert_eq!(pages, counted(list, 12), "`{list}`");
        match pages {
            Some(_) => read += 1,
            None => refused += 1,
        }
    }
    assert!(read > 5_000 && refused > 100_000, "{read} and {refused}");
}

/// The sides of a stack of sheets, scanned one after the other, are put
/// together a sheet at a time: the backs scanned from the last sheet or from
/// the first, the last sheet's missing where there was nothing on it.
#[test]
fn a_stack_scanned_a_side_at_a_time_is_put_together() {
    let scan = |fronts, backs, order| DuplexScan {
        fronts,
        backs,
        order,
    };
    let orders = [BackOrder::Reversed, BackOrder::Forward];
    // A document that is known by its pages' numbers: what each page scanned
    // is of a stack of `pages`, and what is read of them put together.
    for pages in 0..=9u32 {
        for order in orders {
            let mut scanned: Vec<u32> = (1..=pages).step_by(2).collect();
            let mut backs: Vec<u32> = (2..=pages).step_by(2).collect();
            if order == BackOrder::Reversed {
                backs.reverse();
            }
            let sides = (scanned.len() as u32, backs.len() as u32);
            scanned.extend(backs);
            let asked = scan(sides.0, sides.1, order);
            let collated = asked.collated().expect("two sides of one stack");
            let read: Vec<u32> = collated.iter().map(|at| scanned[*at as usize]).collect();
            assert_eq!(read, (1..=pages).collect::<Vec<u32>>(), "{asked:?}");
            assert_eq!(
                DuplexScan {
                    order,
                    ..DuplexScan::of(pages)
                },
                asked
            );
        }
    }
    assert_eq!(DuplexScan::of(4).order, BackOrder::Reversed);

    for (fronts, backs) in [(1, 2), (3, 1), (0, 1), (5, 9), (u32::MAX, 0)] {
        for order in orders {
            let uneven = UnevenSides { fronts, backs };
            assert_eq!(scan(fronts, backs, order).collated(), Err(uneven));
        }
    }
    let uneven = UnevenSides {
        fronts: 3,
        backs: 1,
    };
    assert_eq!(
        uneven.to_string(),
        "3 fronts and 1 back are not the two sides of one stack: it has a back to every front, \
         or to every one but the last"
    );
}
