//! Page numbers and other tokens in the texts at the top and the foot of a
//! document's pages (`docs/features/editing.md`, *Text that differs from page
//! to page*).

use tinker_pdf::pagination::{BatesCounter, PageSet, Parity, TokenProblem, Tokens};
use tinker_pdf::Date;

/// A day whose parts all differ, and none of two digits.
const DATE: Date = Date {
    year: 2026,
    month: 3,
    day: 9,
    hour: 7,
    minute: 5,
    second: 4,
    utc_offset_minutes: Some(0),
};

/// The pages from `first` to `last`, on `parity`'s side.
fn pages(first: u32, last: impl Into<Option<u32>>, parity: Parity) -> PageSet {
    let last = last.into();
    PageSet {
        first,
        last,
        parity,
    }
}

/// A text, the pages it is on, the number of the first where it is given one,
/// and what it says on some of the pages of a document of twelve.
type Expanded = (
    &'static str,
    PageSet,
    Option<u32>,
    &'static [(u32, &'static str)],
);

/// **Each token stands for what it says on each page of its set, and nothing
/// is said on another.**
#[test]
fn tokens_expand_per_page() {
    let labels: Vec<String> = [
        "i", "ii", "iii", "1", "2", "3", "4", "5", "6", "A-1", "A-2", "",
    ]
    .map(str::to_owned)
    .to_vec();
    let all = pages(0, None, Parity::All);
    let table: [Expanded; 14] = [
        (
            "Page {page} of {pages}",
            all,
            None,
            &[(0, "Page 1 of 12"), (11, "Page 12 of 12")],
        ),
        // A run is numbered by its places, or from a number given to it.
        (
            "{page}/{last}/{pages}",
            pages(2, 6, Parity::All),
            None,
            &[(2, "3/7/12"), (6, "7/7/12")],
        ),
        (
            "{page}/{last}/{pages}",
            pages(2, 6, Parity::All),
            Some(1),
            &[(2, "1/5/12"), (3, "2/5/12"), (6, "5/5/12")],
        ),
        // One past the document's end ends with it.
        (
            "{page} of {last}",
            pages(10, 40, Parity::All),
            Some(5),
            &[(10, "5 of 6"), (11, "6 of 6")],
        ),
        // Every other page keeps the number it has among all of them.
        (
            "{page} of {last}",
            pages(1, None, Parity::Odd),
            Some(1),
            &[(2, "2 of 11"), (4, "4 of 11"), (10, "10 of 11")],
        ),
        (
            "{page}",
            pages(1, 5, Parity::Even),
            None,
            &[(1, "2"), (3, "4"), (5, "6")],
        ),
        // The counter counts the pages the text is on.
        ("{bates}", all, None, &[(0, "EX0098-a"), (3, "EX0101-a")]),
        (
            "{bates}",
            pages(1, None, Parity::Odd),
            None,
            &[(2, "EX0098-a"), (6, "EX0100-a")],
        ),
        (
            "{bates}",
            pages(2, 5, Parity::Even),
            None,
            &[(3, "EX0098-a"), (5, "EX0099-a")],
        ),
        (
            "{page:i} {page:I} {page:a} {page:A} {page:000} {last:I} {pages:0000}",
            all,
            Some(26),
            &[(1, "xxvii XXVII aa AA 027 XXXVII 0012")],
        ),
        (
            "{label}",
            all,
            None,
            &[(1, "ii"), (3, "1"), (9, "A-1"), (11, "")],
        ),
        (
            "{date} {date:D.M.YYYY} {date:DD/MM/YY hh:mm:ss} {date:h-m-s} {date:YYYY年M月D日}",
            all,
            None,
            &[(
                5,
                "2026-03-09 9.3.2026 09/03/26 07:05:04 7-5-4 2026年3月9日",
            )],
        ),
        (
            "{file} {file:stem}",
            all,
            None,
            &[(5, "annual.report.pdf annual.report")],
        ),
        ("{{page}} {{{page}}}\n", all, None, &[(0, "{page} {1}\n")]),
    ];
    for (text, pages, start, expected) in table {
        let mut tokens = Tokens::new(DATE);
        tokens.pages = pages;
        tokens.start = start;
        tokens.file = Some("annual.report.pdf".to_owned());
        tokens.bates = Some(BatesCounter {
            prefix: "EX".to_owned(),
            suffix: "-a".to_owned(),
            digits: 4,
            start: 98,
        });
        for &(index, said) in expected {
            let expanded = tokens.expand(text, index, 12, &labels);
            assert_eq!(expanded, Ok(Some(said.to_owned())), "{text} on {index}");
        }
        for index in 0..14 {
            let says = tokens.expand(text, index, 12, &labels).expect("it is one");
            let on = index < 12 && pages.contains(index);
            assert_eq!(says.is_some(), on, "{text} on {index}");
        }
    }
    // A document with no labels has its places for them, and a name with no
    // extension is its own stem.
    let mut tokens = Tokens::new(DATE);
    for (name, stem) in [("README", "README"), (".pdf", ".pdf"), ("a.b", "a")] {
        tokens.file = Some(name.to_owned());
        let said = tokens.expand("{label} {file:stem}", 6, 12, &[]);
        assert_eq!(said, Ok(Some(format!("7 {stem}"))));
    }
}

/// What stands for nothing is refused, with where it is.
#[test]
fn a_token_there_is_none_of_is_refused() {
    let tokens = Tokens::new(DATE);
    let format = |format: &str| TokenProblem::Format(format.to_owned());
    for (text, at, problem) in [
        ("Page {page", 5, TokenProblem::Unclosed),
        ("Page page}", 9, TokenProblem::Unopened),
        ("é {Page}", 3, TokenProblem::Unknown("Page".to_owned())),
        ("{}", 0, TokenProblem::Unknown(String::new())),
        ("{page}{page:x}", 6, format("x")),
        ("{page:}", 0, format("")),
        ("{pages:01}", 0, format("01")),
        ("{label:i}", 0, format("i")),
        ("{date:}", 0, format("")),
        ("{date:MMMM}", 0, format("MMMM")),
        ("{date:YYYY-W}", 0, format("YYYY-W")),
        ("{file}", 0, TokenProblem::NoFileName),
        ("{{{bates}", 2, TokenProblem::NoCounter),
    ] {
        let error = tokens.expand(text, 0, 1, &[]).expect_err(text);
        assert_eq!((error.at, &error.problem), (at, &problem), "{text}");
        // One the page does not have is refused as well.
        assert_eq!(tokens.expand(text, 1, 1, &[]), Err(error));
    }
}
