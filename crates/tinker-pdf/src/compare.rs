//! Two documents compared (`docs/features/content-and-text.md`, "Comparing
//! two documents"): [`Document::compare_text`], a word-level diff of their
//! text in reading order.
//!
//! [`read`] reads each document into words, in three flows. The text and the
//! notes run on from page to page, and [`diff`] finds the fewest words deleted
//! and inserted between two of them and chooses how they are read; the lines
//! that stand on the pages are compared by page, in [`furniture`]. This module
//! puts them together, and makes the report.
//!
//! # A block two documents read apart
//!
//! What a block is taken to be is inferred from its page and the pages round
//! it, so two versions of one document can say it differently: a title in the
//! margin of a two-page document is one no order was found for, and in a
//! three-page one it is the text's. Where every word of a block is changed in
//! its flow, it is looked for among such blocks of the other document's other
//! flows, and compared with the one it is more than half the same as
//! ([`read_apart`]).

use std::ops::Range;

use tinker_pdf_content::Quad;

use crate::{Document, DocumentError};

mod diff;
mod furniture;
mod read;

use diff::{Run, Side};
use furniture::Furniture;
use read::{Flow, Reading, Spellings};

/// The most words deleted and inserted that the search for the fewest goes
/// through at once ([`Document::compare_text`]).
///
/// Two texts further apart are cut first where a stretch of eight words
/// stands once in each, and a part still further apart where the search had
/// come furthest, so that comparing two texts costs a bounded number of steps
/// for each of their words however little they share. Only the second is
/// reported ([`CompareWarning::NotTheFewest`]).
pub const MAX_EDITS_SEARCHED: usize = 1024;

/// The most words of a document a comparison reads: the pages after the one
/// it is reached on are not read, which is reported
/// ([`CompareWarning::TooManyWords`]).
pub const MAX_COMPARED_WORDS: usize = 1 << 22;

/// How many words in a row stand once in each of two texts for the texts to
/// be held equal there before anything is searched.
const ANCHOR_WORDS: usize = 8;

/// What two documents differ in: the answer of [`Document::compare_text`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// The changes, in the new document's reading order: those of its text
    /// first, then those of the notes at the foot of its pages, then those of
    /// the lines that stand on its pages and run through neither. Empty for
    /// two documents whose text is the same.
    pub changes: Vec<ComparisonChange>,
    /// What the comparison had to leave out or could not promise.
    pub warnings: Vec<CompareWarning>,
}

/// One change between two documents.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparisonChange {
    /// What kind of change it is.
    pub class: ChangeClass,
    /// What it is in the old document.
    pub old: ChangeSide,
    /// What it is in the new one.
    pub new: ChangeSide,
}

/// What kind of change a [`ComparisonChange`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeClass {
    /// The new document has it and the old does not.
    Insert,
    /// The old document has it and the new does not.
    Delete,
    /// The new document has the one where the old has the other.
    Replace,
}

/// What a change is in one of the two documents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangeSide {
    /// The words, as the document reads them: in logical order, one space
    /// between two that a space, a gap or a line's end sets apart, a word a
    /// line's end cuts at a hyphen whole. Empty on the side that has none.
    pub text: String,
    /// Where they are drawn, in reading order: a quad for each stretch of
    /// them along a line that has no unchanged word inside it, and, for a
    /// running head or another line that stands on many pages, on every page
    /// it is changed on. Empty too for words that draw nothing: an
    /// `/ActualText` that stands for a picture.
    pub regions: Vec<ChangeRegion>,
    /// On the side that has no words, where they would stand: a quad of no
    /// width at the end of the word before them, or at the start of the word
    /// after them where none is before; for a whole line that runs through no
    /// text, where the other document draws it, on a page that has its page's
    /// text. `None` on a side that has words, and where the document has
    /// nothing to stand beside.
    pub place: Option<ChangeRegion>,
}

/// A part of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChangeRegion {
    /// The page, counted from 0.
    pub page: u32,
    /// The part, in the page's default user space, `/Rotate` not applied.
    pub quad: Quad,
}

/// One of the two documents a comparison is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComparedDocument {
    /// The one the changes are from.
    Old,
    /// The one they are to.
    New,
}

/// What a comparison had to leave out or could not promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompareWarning {
    /// Parts of the two texts are more than [`MAX_EDITS_SEARCHED`] edits
    /// apart. Each was cut where the search for the fewest had come furthest:
    /// the changes are changes between the two texts still, and there may be
    /// more of them than the fewest.
    NotTheFewest {
        /// How many times a part was cut.
        cuts: usize,
    },
    /// A document has more than [`MAX_COMPARED_WORDS`] words, and its pages
    /// from `page` on were not read.
    TooManyWords {
        /// Which of the two.
        document: ComparedDocument,
        /// The first page not read, counted from 0.
        page: u32,
    },
}

/// Why two documents were not compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompareError {
    /// One of them cannot be read: it is encrypted, and no password has opened
    /// it or no handler of this build does.
    Unreadable {
        /// Which of the two.
        document: ComparedDocument,
        /// Why, as [`Document::readable`] says it.
        error: DocumentError,
    },
}

impl std::fmt::Display for CompareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let CompareError::Unreadable { document, error } = self;
        let which = match document {
            ComparedDocument::Old => "old",
            ComparedDocument::New => "new",
        };
        write!(f, "the {which} document cannot be read: {error}")
    }
}

impl std::error::Error for CompareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let CompareError::Unreadable { error, .. } = self;
        Some(error)
    }
}

impl Document {
    /// What changed in the text from this document to `new`, word by word.
    ///
    /// Each document is read in reading order: a tagged one in its structure
    /// tree's, and an untagged one in the order inferred from its pages
    /// ([`Document::inferred_pages`]). Text that runs on from page to page is
    /// compared as it runs, so words that are only set on another line or
    /// another page are no change, and the notes at the foot of the pages are
    /// compared apart from it. A running head, a page number or another line
    /// that stands on a page and runs through no text is compared with those
    /// of the pages that have its page's text, one change for all the pages it
    /// is changed on; a page's number itself is its page's, and no change.
    ///
    /// A word is what UAX #29 finds between two word boundaries and is not
    /// white space, a mark of punctuation a word of its own. Two words are
    /// the same where they are spelled the same, case and accents counted:
    /// a ligature is its letters, canonically equivalent spellings are one,
    /// and a word cut at a line's end by a hyphen is the word without it,
    /// unless either document has it with the hyphen inside a line. The
    /// feature documentation states the rule in full.
    ///
    /// The changes are the fewest words deleted and inserted that make the
    /// one text of the other, as far as [`MAX_EDITS_SEARCHED`] goes: a word
    /// deleted where another is inserted is replaced by it.
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{ChangeClass, Document};
    /// let old = Document::open(std::fs::read("contract-1.pdf")?)?;
    /// let new = Document::open(std::fs::read("contract-2.pdf")?)?;
    /// for change in old.compare_text(&new)?.changes {
    ///     if change.class == ChangeClass::Replace {
    ///         println!("{:?} became {:?}", change.old.text, change.new.text);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// [`CompareError::Unreadable`] when one of the two is encrypted and
    /// [`Document::readable`] refuses it.
    pub fn compare_text(&self, new: &Document) -> Result<Comparison, CompareError> {
        for (read, document) in [(self, ComparedDocument::Old), (new, ComparedDocument::New)] {
            read.readable()
                .map_err(|error| CompareError::Unreadable { document, error })?;
        }
        let (spellings, old, new) = read::both(self, new);
        Ok(text(&spellings, &old, &new))
    }
}

/// A part of the two documents compared word by word: the words of each, by
/// their numbers in its [`Reading`], and the stretches they share, by the
/// same numbers.
struct Strand {
    old: Range<usize>,
    new: Range<usize>,
    runs: Vec<Run>,
}

impl Strand {
    /// The words `old` and `new` compared.
    fn of(
        (from, old): (&Reading, Range<usize>),
        (to, new): (&Reading, Range<usize>),
        cuts: &mut usize,
    ) -> Strand {
        let ((a, edges_a), (b, edges_b)) = (from.compared(old.clone()), to.compared(new.clone()));
        let side = Side {
            words: &a,
            edges: &edges_a,
        };
        let other = Side {
            words: &b,
            edges: &edges_b,
        };
        let mut runs = diff::shared(side, other, cuts);
        for run in &mut runs {
            run.old += old.start;
            run.new += new.start;
        }
        Strand { old, new, runs }
    }
}

/// What lies between the stretches `runs` that the words `old` and `new`
/// share, as the words of each.
fn gaps(runs: &[Run], old: &Range<usize>, new: &Range<usize>) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::with_capacity(runs.len() + 1);
    let (mut a, mut b) = (old.start, new.start);
    let end = Run {
        old: old.end,
        new: new.end,
        len: 0,
    };
    for run in runs.iter().chain([&end]) {
        if a < run.old || b < run.new {
            out.push((a..run.old, b..run.new));
        }
        (a, b) = (run.old + run.len, run.new + run.len);
    }
    out
}

/// The changes between two documents read into words.
fn text(spellings: &Spellings, old: &Reading, new: &Reading) -> Comparison {
    let mut cuts = 0usize;
    let mut strands: Vec<Strand> = [Flow::Body, Flow::Notes]
        .into_iter()
        .map(|flow| Strand::of((old, old.flow(flow)), (new, new.flow(flow)), &mut cuts))
        .collect();
    let runs = strands
        .iter()
        .flat_map(|strand| strand.runs.iter().copied());
    let mut furniture = Furniture::of(spellings, old, new, runs);

    // The blocks no word of which is shared, flow by flow.
    let mut unshared = [Vec::new(), Vec::new()];
    for strand in &strands {
        let runs = strand.runs.iter().map(|run| run.old..run.old + run.len);
        unshared[0].push(blocks_changed(old, spellings, &strand.old, runs));
        let runs = strand.runs.iter().map(|run| run.new..run.new + run.len);
        unshared[1].push(blocks_changed(new, spellings, &strand.new, runs));
    }
    unshared[0].push(furniture.blocks(0, old, spellings));
    unshared[1].push(furniture.blocks(1, new, spellings));
    let apart = read_apart(unshared, old, new, &mut cuts);
    // A block read in two flows is compared by itself, and is no change in
    // either flow.
    let mut taken = [vec![false; old.words.len()], vec![false; new.words.len()]];
    for strand in &apart {
        for (taken, words) in taken.iter_mut().zip([&strand.old, &strand.new]) {
            taken.get_mut(words.clone()).unwrap_or_default().fill(true);
        }
    }
    furniture.leave(0, &taken[0]);
    furniture.leave(1, &taken[1]);
    let flows = strands.len();
    strands.extend(apart);

    let mut found: Vec<((usize, usize), ComparisonChange)> = Vec::new();
    for (number, strand) in strands.iter().enumerate() {
        for (olds, news) in gaps(&strand.runs, &strand.old, &strand.new) {
            let rest = |words: &Range<usize>, taken: &[bool]| -> Vec<usize> {
                let free = |at: &usize| number >= flows || taken.get(*at) != Some(&true);
                words.clone().filter(free).collect()
            };
            let (a, b) = (rest(&olds, &taken[0]), rest(&news, &taken[1]));
            let class = match (a.is_empty(), b.is_empty()) {
                (true, true) => continue,
                (true, false) => ChangeClass::Insert,
                (false, true) => ChangeClass::Delete,
                (false, false) => ChangeClass::Replace,
            };
            found.push((
                (news.start, olds.start),
                ComparisonChange {
                    class,
                    old: side(old, spellings, &a, &olds, &strand.old),
                    new: side(new, spellings, &b, &news, &strand.new),
                },
            ));
        }
    }
    crate::sort::by_key(&mut found, |(at, _)| *at);
    let mut changes: Vec<ComparisonChange> = found.into_iter().map(|(_, change)| change).collect();
    changes.extend(furniture.changes(spellings, old, new, &mut cuts));

    let mut warnings = Vec::new();
    if cuts > 0 {
        warnings.push(CompareWarning::NotTheFewest { cuts });
    }
    for (read, document) in [(old, ComparedDocument::Old), (new, ComparedDocument::New)] {
        let page = read.unread;
        warnings.extend(page.map(|page| CompareWarning::TooManyWords { document, page }));
    }
    Comparison { changes, warnings }
}

/// A change's side: the words `words`, which stand in the gap `gap` of the
/// words `all` compared with it.
fn side(
    reading: &Reading,
    spellings: &Spellings,
    words: &[usize],
    gap: &Range<usize>,
    all: &Range<usize>,
) -> ChangeSide {
    let before = gap.start.checked_sub(1).filter(|at| *at >= all.start);
    let after = Some(gap.end).filter(|at| *at < all.end);
    let place = || {
        let before = before.and_then(|at| reading.edge(at, true));
        before.or_else(|| reading.edge(after?, false))
    };
    ChangeSide {
        text: reading.text(words, spellings),
        regions: reading.regions(words),
        place: words.is_empty().then(place).flatten(),
    }
}

/// The blocks the two documents read in different flows, each compared with
/// the one it is.
///
/// Such a block is changed whole in its flow, since the other document has it
/// in another. So the blocks of each flow of the old document that share no
/// word with it, `unshared`, are aligned with those of each other flow of the
/// new one, in the documents' order, and two blocks that share more than half
/// of the longer one's words are the same block.
fn read_apart(
    unshared: [Vec<Vec<Range<usize>>>; 2],
    old: &Reading,
    new: &Reading,
    cuts: &mut usize,
) -> Vec<Strand> {
    let [mut olds, mut news] = unshared;
    let mut out = Vec::new();
    for (from, a) in olds.iter_mut().enumerate() {
        for (to, b) in news.iter_mut().enumerate() {
            if from == to || a.is_empty() || b.is_empty() {
                continue;
            }
            // Each word's number and its block's.
            let words = |blocks: &[Range<usize>], reading: &Reading| -> (Vec<u32>, Vec<usize>) {
                let mut out = (Vec::new(), Vec::new());
                for (number, block) in blocks.iter().enumerate() {
                    out.0.extend(reading.compared(block.clone()).0);
                    out.1.resize(out.0.len(), number);
                }
                out
            };
            let ((keys_a, blocks_a), (keys_b, blocks_b)) = (words(a, old), words(b, new));
            let aligned = diff::align(&keys_a, &keys_b);
            *cuts += aligned.cuts;
            // The alignment is in both orders, so the words two blocks share
            // are one after the other.
            let mut shared: Vec<((usize, usize), usize)> = Vec::new();
            for run in &aligned.runs {
                for by in 0..run.len {
                    let (Some(x), Some(y)) =
                        (blocks_a.get(run.old + by), blocks_b.get(run.new + by))
                    else {
                        continue;
                    };
                    match shared.last_mut() {
                        Some((pair, words)) if *pair == (*x, *y) => *words += 1,
                        _ => shared.push(((*x, *y), 1)),
                    }
                }
            }
            let (mut same_a, mut same_b) = (vec![false; a.len()], vec![false; b.len()]);
            for ((x, y), words) in shared {
                let (Some(one), Some(other)) = (a.get(x), b.get(y)) else {
                    continue;
                };
                if 2 * words > one.len().max(other.len()) {
                    out.push(Strand::of((old, one.clone()), (new, other.clone()), cuts));
                    for (same, at) in [(&mut same_a, x), (&mut same_b, y)] {
                        if let Some(same) = same.get_mut(at) {
                            *same = true;
                        }
                    }
                }
            }
            for (blocks, same) in [(&mut *a, same_a), (&mut *b, same_b)] {
                let mut same = same.into_iter();
                blocks.retain(|_| same.next() != Some(true));
            }
        }
    }
    out
}

/// The blocks of `words` that hold a letter and none of the stretches
/// `shared`, which are in order: a block with no letter in it, a number, is
/// too little to know one by.
fn blocks_changed(
    reading: &Reading,
    spellings: &Spellings,
    words: &Range<usize>,
    shared: impl Iterator<Item = Range<usize>>,
) -> Vec<Range<usize>> {
    let mut shared = shared.peekable();
    let mut out = Vec::new();
    let mut start = words.start;
    let all = reading.words.get(words.clone()).unwrap_or_default();
    for block in all.chunk_by(|a, b| a.block == b.block) {
        let end = start + block.len();
        while shared.next_if(|run| run.end <= start).is_some() {}
        let whole = shared.peek().is_none_or(|run| run.start >= end);
        if whole && reading.letters(start..end, spellings) {
            out.push(start..end);
        }
        start = end;
    }
    out
}
