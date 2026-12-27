//! Which pages of a document are meant, as a person writes it.
//!
//! Feature documentation: `docs/features/editing.md`, *Naming pages*.
//!
//! What is done to some of a document's pages is told which in a line of text:
//! `1-3,8,last`. [`PageRanges`] is the one grammar for it, so that a list says
//! the same wherever it is given. It is read once, before there is a document
//! to hold it to, and then says which pages a document of any length has of
//! it: [`PageRanges::pages`] passes over what is not there, as a run over a
//! directory of files wants, and [`PageRanges::check`] says what is not, for
//! whoever would otherwise do less than was asked.
//!
//! [`DuplexScan`] is an order of pages no list says: that of a stack of
//! two-sided sheets which were scanned one side and then the other.

use std::collections::HashSet;

use crate::pagination::{PageSet, Parity};

/// Which pages of a document are meant, as a person writes it.
///
/// ```text
/// list  = item *( "," item )
/// item  = [ "not" ] ( pages / side [ pages ] )
/// side  = "odd" / "even"
/// pages = page [ "-" page ]
/// page  = number / [ number ] "last"
/// ```
///
/// | Written | The pages |
/// | --- | --- |
/// | `4` | the fourth |
/// | `2-5` | the second to the fifth |
/// | `last` | the last |
/// | `2last` | the second last: a number before `last` counts from the end |
/// | `3-last` | the third and all after it |
/// | `3last-last` | the last three |
/// | `odd`, `even` | every other page, from the first or from the second |
/// | `odd 4-9` | those of a range: the fifth, the seventh and the ninth |
/// | `not 4` | every page but the fourth |
/// | `1-9,not even,not last` | the odd ones of the first nine, but not the last page |
///
/// The pages come in the order of the list, and one it names twice comes
/// twice. What stands after a `not` is taken out of all the list names,
/// wherever in it the `not` is, and out of every page where the list names
/// none.
///
/// Pages are numbered from 1 by their places, whatever labels they bear. The
/// words are read in capitals too, and white space between any two parts is
/// passed over: `not4` and `1 - 3` are `not 4` and `1-3`.
///
/// ```
/// use tinker_pdf::page_ranges::PageRanges;
///
/// # fn main() -> Result<(), tinker_pdf::page_ranges::PageRangeError> {
/// let list = PageRanges::parse("last,1-5,not 3")?;
/// // By their places, counted from zero.
/// assert_eq!(list.pages(9), [8, 0, 1, 3, 4]);
/// assert_eq!(list.pages(2), [1, 0, 1]);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageRanges {
    /// What the list names, in its order: nothing for every page.
    named: Vec<Run>,
    /// What stands in it after a `not`.
    left_out: Vec<Run>,
}

/// A page by its number, as a list has it.
///
/// ```
/// # use tinker_pdf::page_ranges::{PageNumber, PageRanges};
/// // A program that asks which page, and not which pages.
/// let list = PageRanges::from(PageNumber::FromEnd(1));
/// assert_eq!(list, PageRanges::parse("last")?);
/// assert_eq!(list.pages(12), [11]);
/// assert_eq!(PageNumber::FromEnd(2).to_string(), "2last");
/// # Ok::<(), tinker_pdf::page_ranges::PageRangeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageNumber {
    /// Counted from the first page, which is 1.
    FromStart(u32),
    /// Counted back from the last page, which is 1.
    FromEnd(u32),
}

/// The pages from one to another, or every other one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    first: PageNumber,
    last: PageNumber,
    side: Parity,
}

/// Why a list of pages could not be read, or is not one for a document.
///
/// What is wrong with a list that somebody typed, for a document of nine pages:
///
/// ```
/// # use tinker_pdf::page_ranges::{PageRangeError, PageRangeProblem, PageRanges};
/// let read = |typed: &str| PageRanges::parse(typed).and_then(|list| list.check(9).map(|()| list));
/// let PageRangeError { item, problem } = read("1-3,7-12").err().ok_or("it has them all")?;
/// assert_eq!(item, "7-12");
/// assert!(matches!(problem, PageRangeProblem::NoPage { count: 9, .. }));
/// assert!(read("1-3,7-last").is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRangeError {
    /// The item of the list it is about, as it is written.
    pub item: String,
    /// What is wrong with it.
    pub problem: PageRangeProblem,
}

/// What is wrong with an item of a list of pages.
///
/// ```
/// # use tinker_pdf::page_ranges::{PageRangeProblem, PageRanges};
/// let problem = |typed: &str| PageRanges::parse(typed).err().map(|error| error.problem);
/// assert_eq!(problem("two"), Some(PageRangeProblem::NotPages));
/// assert_eq!(problem("0-3"), Some(PageRangeProblem::Zero));
/// assert_eq!(problem("5-2"), Some(PageRangeProblem::Backwards));
/// // Meant for the page before the last, which is `2last`.
/// assert_eq!(problem("last-1"), Some(PageRangeProblem::TowardsTheStart));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageRangeProblem {
    /// It is neither a page nor a range.
    ///
    /// Remedy: write pages as `1`, `2-5` or `last`, with a comma between two of
    /// them.
    NotPages,
    /// It has a page 0, and the first page is 1, from either end.
    ///
    /// Remedy: write the first page as 1.
    Zero,
    /// The first page of the range comes after its last one.
    ///
    /// Remedy: write the first page first: `2-5`.
    Backwards,
    /// The range goes from a page counted from the end to one counted from the
    /// start. `last-1` is such a one, and not the page before the last, which
    /// is `2last`.
    ///
    /// Remedy: write the page before the last as `2last`.
    TowardsTheStart,
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has.
    NoPage {
        /// The page.
        page: PageNumber,
        /// How many pages the document has.
        count: u32,
    },
    /// In a document of so many pages, the first page of the range comes
    /// after its last one.
    ///
    /// Remedy: name a range that so short a document has.
    Crossed {
        /// How many pages the document has.
        count: u32,
    },
    /// A document of so many pages has none of it, or none that the list does
    /// not leave out.
    ///
    /// Remedy: name pages that the document has and that the list does not
    /// leave out.
    Empty {
        /// How many pages the document has.
        count: u32,
    },
}

impl PageRanges {
    /// Reads a list.
    ///
    /// # Errors
    ///
    /// [`PageRangeError`] for the first item that is none, which is one no
    /// document has pages of: a list is not held to a document here.
    pub fn parse(text: &str) -> Result<PageRanges, PageRangeError> {
        let mut list = PageRanges::default();
        for item in text.split(',') {
            let (not, run) = read(item).map_err(|problem| PageRangeError {
                item: item.trim().to_string(),
                problem,
            })?;
            match not {
                true => list.left_out.push(run),
                false => list.named.push(run),
            }
        }
        Ok(list)
    }

    /// Those a document of `count` pages has, by their places counted from
    /// zero, in the order of the list.
    ///
    /// What the document does not have is passed over, and a range is cut at
    /// its first page and its last before it is counted out, so a list costs
    /// what the document has of it.
    #[must_use]
    pub fn pages(&self, count: u32) -> Vec<u32> {
        self.items(count).into_iter().flatten().collect()
    }

    /// The same, for each item of the list that names pages: one for every
    /// page where none does.
    ///
    /// ```
    /// # use tinker_pdf::page_ranges::PageRanges;
    /// // A file for each part of the list, of a document of ten pages.
    /// let parts = PageRanges::parse("1-3,4-7,8-last,not 5")?;
    /// assert_eq!(parts.items(10), [vec![0, 1, 2], vec![3, 5, 6], vec![7, 8, 9]]);
    /// # Ok::<(), tinker_pdf::page_ranges::PageRangeError>(())
    /// ```
    #[must_use]
    pub fn items(&self, count: u32) -> Vec<Vec<u32>> {
        let left_out = self.left_out.iter().filter_map(|run| run.of(count));
        let left_out: HashSet<u32> = left_out.flat_map(|set| set.of(count)).collect();
        let items = self.named().iter().map(|run| {
            let pages = run.of(count).into_iter().flat_map(|set| set.of(count));
            pages.filter(|page| !left_out.contains(page)).collect()
        });
        items.collect()
    }

    /// Holds the list to a document of `count` pages, all of which it is to
    /// have: every page the list numbers is there, no range runs backwards,
    /// and none of the items that name pages comes to nothing.
    ///
    /// ```
    /// # use tinker_pdf::page_ranges::PageRanges;
    /// let list = PageRanges::parse("1,20")?;
    /// // The pages it has of a short document, and whether that is what was asked for.
    /// assert_eq!(list.pages(9), [0]);
    /// assert!(list.check(9).is_err());
    /// assert!(list.check(20).is_ok());
    /// # Ok::<(), tinker_pdf::page_ranges::PageRangeError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PageRangeError`] for the first item it is not so of, those after a
    /// `not` last.
    pub fn check(&self, count: u32) -> Result<(), PageRangeError> {
        let refused = |not: bool, run: &Run, problem: PageRangeProblem| PageRangeError {
            item: Item(not, run).to_string(),
            problem,
        };
        let named = self.named.iter().map(|run| (false, run));
        for (not, run) in named.chain(self.left_out.iter().map(|run| (true, run))) {
            run.check(count)
                .map_err(|problem| refused(not, run, problem))?;
        }
        let empty = |(_, pages): &(&Run, Vec<u32>)| pages.is_empty();
        match self.named().iter().zip(self.items(count)).find(empty) {
            Some((run, _)) => Err(refused(false, run, PageRangeProblem::Empty { count })),
            None => Ok(()),
        }
    }

    /// The run of pages it is in a document of `count`, where it is one: a
    /// list of one item, which leaves nothing out. A range to `last` has no
    /// last page here ([`PageSet::last`]), so that it goes to the end of a
    /// document that is given more pages too.
    ///
    /// `None` for any other list, and for a run the document has no page of.
    ///
    /// ```
    /// # use tinker_pdf::page_ranges::PageRanges;
    /// // From the third page on, however many there will be.
    /// let rest = PageRanges::parse("3-last")?.run(9).ok_or("not one run")?;
    /// assert_eq!((rest.first, rest.last), (2, None));
    /// assert!(rest.contains(20));
    /// assert!(PageRanges::parse("1,3")?.run(9).is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn run(&self, count: u32) -> Option<PageSet> {
        let ([run], []) = (&self.named[..], &self.left_out[..]) else {
            return None;
        };
        let set = run.of(count)?;
        Some(PageSet {
            last: set.last.filter(|_| run.last != PageNumber::FromEnd(1)),
            ..set
        })
    }

    /// What it names: every page, where nothing is said.
    fn named(&self) -> &[Run] {
        match self.named.is_empty() {
            true => &[Run::EVERY_PAGE],
            false => &self.named,
        }
    }
}

impl From<PageNumber> for PageRanges {
    /// The list of that page alone. A page 0 is none.
    fn from(page: PageNumber) -> PageRanges {
        PageRanges {
            named: vec![Run {
                first: page,
                last: page,
                side: Parity::All,
            }],
            left_out: Vec::new(),
        }
    }
}

impl Run {
    const EVERY_PAGE: Run = Run {
        first: PageNumber::FromStart(1),
        last: PageNumber::FromEnd(1),
        side: Parity::All,
    };

    /// Those of it a document of `count` pages has, or `None` where it has
    /// none between the two ends.
    fn of(&self, count: u32) -> Option<PageSet> {
        let first = self.first.place(count).max(0);
        let last = self.last.place(count).min(i64::from(count) - 1);
        if first > last {
            return None;
        }
        Some(PageSet {
            first: u32::try_from(first).ok()?,
            last: Some(u32::try_from(last).ok()?),
            parity: self.side,
        })
    }

    /// Whether a document of `count` pages has both ends of it, the first no
    /// later than the last.
    fn check(&self, count: u32) -> Result<(), PageRangeProblem> {
        for page in [self.last, self.first] {
            if !(0..i64::from(count)).contains(&page.place(count)) {
                return Err(PageRangeProblem::NoPage { page, count });
            }
        }
        match self.first.place(count) > self.last.place(count) {
            true => Err(PageRangeProblem::Crossed { count }),
            false => Ok(()),
        }
    }
}

impl PageNumber {
    /// Its place in a document of `count` pages, counted from zero: before
    /// the first page or after the last where the document has no such page.
    fn place(self, count: u32) -> i64 {
        match self {
            PageNumber::FromStart(number) => i64::from(number) - 1,
            PageNumber::FromEnd(number) => i64::from(count) - i64::from(number),
        }
    }
}

/// Reads one item of a list, and whether it is one the list leaves out.
fn read(item: &str) -> Result<(bool, Run), PageRangeProblem> {
    let mut rest = Rest(item);
    let not = rest.word("not");
    let side = match (rest.word("odd"), rest.word("even")) {
        (true, false) => Parity::Odd,
        (false, true) => Parity::Even,
        (false, false) => Parity::All,
        (true, true) => return Err(PageRangeProblem::NotPages),
    };
    if side != Parity::All && rest.is_empty() {
        let run = Run {
            side,
            ..Run::EVERY_PAGE
        };
        return Ok((not, run));
    }
    let first = rest.page().ok_or(PageRangeProblem::NotPages)?;
    let last = match rest.word("-") {
        true => rest.page().ok_or(PageRangeProblem::NotPages)?,
        false => first,
    };
    if !rest.is_empty() {
        return Err(PageRangeProblem::NotPages);
    }
    let zero = |page| matches!(page, PageNumber::FromStart(0) | PageNumber::FromEnd(0));
    if zero(first) || zero(last) {
        return Err(PageRangeProblem::Zero);
    }
    match (first, last) {
        (PageNumber::FromStart(first), PageNumber::FromStart(last)) if first > last => {
            Err(PageRangeProblem::Backwards)
        }
        (PageNumber::FromEnd(first), PageNumber::FromEnd(last)) if first < last => {
            Err(PageRangeProblem::Backwards)
        }
        (PageNumber::FromEnd(_), PageNumber::FromStart(_)) => {
            Err(PageRangeProblem::TowardsTheStart)
        }
        _ => Ok((not, Run { first, last, side })),
    }
}

/// What is left to read of an item.
struct Rest<'a>(&'a str);

impl Rest<'_> {
    fn is_empty(&self) -> bool {
        self.0.trim_start().is_empty()
    }

    /// Reads past `word`, in either case, where it is next. Returns whether it
    /// was.
    fn word(&mut self, word: &str) -> bool {
        let text = self.0.trim_start();
        let next = text.get(..word.len());
        if !next.is_some_and(|next| next.eq_ignore_ascii_case(word)) {
            return false;
        }
        self.0 = text.get(word.len()..).unwrap_or_default();
        true
    }

    /// Reads the page that is next, where one is: a number, with a sign and
    /// zeros before it if it has them, and the word after it.
    fn page(&mut self) -> Option<PageNumber> {
        let text = self.0.trim_start();
        let unsigned = text.strip_prefix('+').unwrap_or(text);
        let end = unsigned.find(|c: char| !c.is_ascii_digit());
        let (digits, rest) = unsigned.split_at(end.unwrap_or(unsigned.len()));
        if digits.is_empty() {
            return self.word("last").then_some(PageNumber::FromEnd(1));
        }
        let number = digits.parse().ok()?;
        self.0 = rest;
        Some(match self.word("last") {
            true => PageNumber::FromEnd(number),
            false => PageNumber::FromStart(number),
        })
    }
}

impl core::fmt::Display for PageRanges {
    /// As a list is written that names these pages: `1-3,odd 5-last,not 7`.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let named = match self.left_out.is_empty() {
            true => self.named(),
            false => &self.named,
        };
        let named = named.iter().map(|run| Item(false, run));
        let items = named.chain(self.left_out.iter().map(|run| Item(true, run)));
        for (at, item) in items.enumerate() {
            if at > 0 {
                f.write_str(",")?;
            }
            item.fmt(f)?;
        }
        Ok(())
    }
}

/// An item as it is written, with whether it stands after a `not`.
struct Item<'a>(bool, &'a Run);

impl core::fmt::Display for Item<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Item(not, run) = self;
        if *not {
            f.write_str("not ")?;
        }
        let every_page = Run {
            side: run.side,
            ..Run::EVERY_PAGE
        };
        let side = match run.side {
            Parity::All => "",
            Parity::Odd => "odd",
            Parity::Even => "even",
        };
        f.write_str(side)?;
        if !side.is_empty() {
            if **run == every_page {
                return Ok(());
            }
            f.write_str(" ")?;
        }
        run.first.fmt(f)?;
        if run.last != run.first {
            write!(f, "-{}", run.last)?;
        }
        Ok(())
    }
}

impl core::fmt::Display for PageNumber {
    /// As a list has it: `7`, `last`, `2last`.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PageNumber::FromStart(number) => write!(f, "{number}"),
            PageNumber::FromEnd(1) => f.write_str("last"),
            PageNumber::FromEnd(number) => write!(f, "{number}last"),
        }
    }
}

impl core::fmt::Display for PageRangeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let item = &self.item;
        let of = |count: u32| match count {
            1 => "a document of 1 page".to_string(),
            _ => format!("a document of {count} pages"),
        };
        match self.problem {
            PageRangeProblem::NotPages => write!(f, "`{item}` is not a page or a range"),
            PageRangeProblem::Zero => f.write_str("pages are numbered from 1"),
            PageRangeProblem::Backwards => write!(f, "`{item}` runs backwards"),
            PageRangeProblem::TowardsTheStart => write!(
                f,
                "`{item}` goes from a page counted from the end to one counted from the start; \
                 the page before the last is `2last`"
            ),
            PageRangeProblem::NoPage { page, count } => {
                write!(f, "`{item}`: {} has no page {page}", of(count))
            }
            PageRangeProblem::Crossed { count } => {
                write!(f, "`{item}` runs backwards in {}", of(count))
            }
            PageRangeProblem::Empty { count } => {
                write!(f, "`{item}` comes to no page of {}", of(count))
            }
        }
    }
}

impl std::error::Error for PageRangeError {}

/// A stack of two-sided sheets scanned by a scanner that reads one side: every
/// front, and after them every back.
///
/// ```
/// use tinker_pdf::page_ranges::DuplexScan;
///
/// # fn main() -> Result<(), tinker_pdf::page_ranges::UnevenSides> {
/// // Three sheets in one document: 1, 3, 5, and the stack turned over, 6, 4, 2.
/// let scan = DuplexScan::of(6);
/// assert_eq!(scan.collated()?, [0, 5, 1, 4, 2, 3]);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuplexScan {
    /// How many fronts there are.
    pub fronts: u32,
    /// How many backs there are: as many, or one fewer where the last sheet
    /// has nothing on its back and it was not scanned.
    pub backs: u32,
    /// Which back comes first.
    pub order: BackOrder,
}

/// In which order the backs of a stack of sheets were scanned.
///
/// ```
/// # use tinker_pdf::page_ranges::{BackOrder, DuplexScan};
/// // The backs were put into the scanner in the order of the sheets, and not turned over as
/// // they lay.
/// let scan = DuplexScan { order: BackOrder::Forward, ..DuplexScan::of(6) };
/// assert_eq!(scan.collated()?, [0, 3, 1, 4, 2, 5]);
/// # Ok::<(), tinker_pdf::page_ranges::UnevenSides>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackOrder {
    /// That of the last sheet first, as they come of a stack that is turned
    /// over as it lies and fed again.
    #[default]
    Reversed,
    /// That of the first sheet first.
    Forward,
}

/// Sides that are not the two of one stack: there is neither a back to every
/// front nor one to every front but the last.
///
/// Remedy: give as many backs as there are fronts, or one fewer.
///
/// ```
/// # use tinker_pdf::page_ranges::{BackOrder, DuplexScan, UnevenSides};
/// // Two sheets went through the scanner as one.
/// let scan = DuplexScan { fronts: 10, backs: 8, order: BackOrder::Reversed };
/// assert_eq!(scan.collated(), Err(UnevenSides { fronts: 10, backs: 8 }));
/// let scan = DuplexScan { backs: 9, ..scan };
/// assert!(scan.collated().is_ok(), "the last sheet has nothing on its back");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnevenSides {
    /// How many fronts there are.
    pub fronts: u32,
    /// How many backs there are.
    pub backs: u32,
}

impl DuplexScan {
    /// That of a document of `count` pages which has both sides: one front
    /// more than it has backs, where the count is odd.
    #[must_use]
    pub fn of(count: u32) -> DuplexScan {
        DuplexScan {
            fronts: count.div_ceil(2),
            backs: count / 2,
            order: BackOrder::default(),
        }
    }

    /// The pages in the order they are read, each front before the back of its
    /// sheet: by their places in a document that has all the fronts and after
    /// them all the backs, as each were scanned.
    ///
    /// # Errors
    ///
    /// [`UnevenSides`], where a side was not scanned or was scanned twice: which
    /// one cannot be told, and every page after it would be put with a sheet
    /// that is not its own.
    pub fn collated(&self) -> Result<Vec<u32>, UnevenSides> {
        let DuplexScan {
            fronts,
            backs,
            order,
        } = *self;
        if backs > fronts || fronts - backs > 1 {
            return Err(UnevenSides { fronts, backs });
        }
        let sheets = (0..fronts).flat_map(|sheet| {
            let scanned = match order {
                BackOrder::Forward => sheet,
                BackOrder::Reversed => backs.saturating_sub(sheet.saturating_add(1)),
            };
            let back = (sheet < backs).then(|| fronts.saturating_add(scanned));
            [Some(sheet), back].into_iter().flatten()
        });
        Ok(sheets.collect())
    }
}

impl core::fmt::Display for UnevenSides {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let side = |count: u32, side: &str| match count {
            1 => format!("1 {side}"),
            _ => format!("{count} {side}s"),
        };
        write!(
            f,
            "{} and {} are not the two sides of one stack: it has a back to every front, or to \
             every one but the last",
            side(self.fronts, "front"),
            side(self.backs, "back")
        )
    }
}

impl std::error::Error for UnevenSides {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's place is counted without overflow at either end of what a list
    /// can say, and a run is cut to the pages there are.
    #[test]
    fn a_run_is_cut_to_the_pages_there_are() {
        let all = [0, 1, 2, u32::MAX];
        for count in all {
            for number in [1, 2, u32::MAX] {
                let start = PageNumber::FromStart(number).place(count);
                let end = PageNumber::FromEnd(number).place(count);
                assert_eq!(start, i64::from(number) - 1);
                assert_eq!(end + start + 1, i64::from(count));
            }
        }
        let run = Run {
            first: PageNumber::FromEnd(u32::MAX),
            last: PageNumber::FromStart(u32::MAX),
            side: Parity::All,
        };
        assert_eq!(run.of(0), None);
        for count in [1, 7, u32::MAX] {
            let whole = PageSet {
                last: Some(count - 1),
                ..PageSet::default()
            };
            assert_eq!(run.of(count), Some(whole));
        }
    }
}
