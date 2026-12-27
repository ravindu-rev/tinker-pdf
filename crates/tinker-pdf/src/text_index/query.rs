//! The text index's typed queries (`docs/design/text-index.md`, "Queries"):
//! a [`Query`] is a value — a term, a phrase, a term within an edit distance,
//! AND, OR, NOT and proximity — and [`TextIndex::query`] answers it by merging
//! sorted lists of matches.
//!
//! # Matches
//!
//! A **match** is a set of word positions of one document, on the page its
//! first word stands on. Each operator makes its matches from its operands'
//! lists, every list sorted by document and then by its words compared as
//! sorted lists — the order hits come in, since a word's page never falls as
//! its position rises — and every list free of repeats:
//!
//! - **`Term`**: one match for each posting of its term.
//! - **`Phrase`**: one match for each position `p` at which the first word's
//!   term stands and the `i`-th word's at `p + i`, all in one run: the words'
//!   postings walked together, each list at its word's offset.
//! - **`Fuzzy`**: the matches of every term within the distance of its term,
//!   found by the walk `fuzzy` states, merged.
//! - **`And`**: on each page where every operand has a match, one match holding
//!   every operand's words on that page. The operators combine on the page,
//!   because a hit names a page and boxes words on it.
//! - **`Or`**: every operand's matches, merged; a match two operands make is
//!   one.
//! - **`Not`**: the matches of `include` on pages where `exclude` has none — a
//!   difference, never a complement, which has no bound.
//! - **`Near`**: for each match of `left` whose words are in one run, the
//!   nearest match of `right` in that run that shares none of its words, its
//!   distance — the fewest positions between a word of one and a word of the
//!   other — at most `within`, on either side; the earlier of two at one
//!   distance; one match holding both. A match of `left` with none is no
//!   match.
//!
//! Every string a query holds is folded as the index folded its terms and must
//! be one word, the segment UAX #29 and `TextLine::words` keep; a caller who
//! means several says [`Query::Phrase`].

use std::fmt;

use tinker_pdf_content::{is_word, word_boundaries, SearchOptions};

use super::fuzzy::{self, MAX_EDIT_DISTANCE};
use super::postings::Entry;
use super::{DocumentId, IndexedWord, TextIndex};
use crate::stats::{self, Counter};
use crate::{PageQuads, Stats};

/// The most positions a [`Query::Near`] may put between a word of one operand
/// and a word of the other: 1 000, a few pages of dense prose. A `Near` past
/// it is refused ([`QueryError::OverCap`]) rather than answered.
///
/// A bound on work: each match of `left` reads the matches of `right` that
/// start within the distance of it, so what one `Near` reads grows with the
/// distance a caller states. Two words a thousand apart share a passage only
/// loosely; `And`, on the page, answers that question.
///
/// | | Positions |
/// | --- | --- |
/// | The most any fixture in this repository asks: the firing test's, at the cap and one past it | 1 000 |
/// | Any other fixture here: `tests/text_index.rs`'s proximity queries | under 20 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **1 000** |
///
/// The three zeros are facts about what those paths do: none of them builds
/// or asks an index, which only a caller does.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "A late rate is charged.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Appeals are heard in March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "No appeal after the first of April.");
/// # });
/// # let appeals = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexOptions, Query, QueryError, TextIndex, MAX_PROXIMITY};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let near = |within: u32| {
///     let word = |word: &str| Box::new(Query::Term(word.to_owned()));
///     index.query(&Query::Near { left: word("rates"), right: word("due"), within })
/// };
/// assert_eq!(near(MAX_PROXIMITY)?.len(), 1);
/// let (asked, cap) = (MAX_PROXIMITY + 1, MAX_PROXIMITY);
/// assert_eq!(near(asked), Err(QueryError::OverCap { asked, cap }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_PROXIMITY: u32 = 1_000;

/// A question a [`TextIndex`] answers ([`TextIndex::query`]): a typed value,
/// never a string to parse.
///
/// Each string is folded as the index folded its terms and must be one word:
/// one that folds to no word or to more than one is
/// [`QueryError::NotOneWord`].
///
/// A phrase, or either of two words that stand near a third:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "A late rate is charged.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Appeals are heard in March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "No appeal after the first of April.");
/// # });
/// # let appeals = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexOptions, Query, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// index.add(&appeals)?;
/// let term = |word: &str| Query::Term(word.to_owned());
/// let phrase = Query::Phrase(["due", "in", "March"].map(str::to_owned).to_vec());
/// let near = Query::Near {
///     left: Box::new(Query::Or(vec![term("rates"), term("heard")])),
///     right: Box::new(term("March")),
///     within: 2,
/// };
/// assert_eq!((index.query(&phrase)?.len(), index.query(&near)?.len()), (1, 1));
/// assert_eq!(index.query(&Query::And(vec![term("water"), term("late")]))?.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Query {
    /// Every place the word stands.
    Term(String),
    /// The words at consecutive positions, in this order, all in one run.
    Phrase(Vec<String>),
    /// Every place a word stands whose term is at most `distance` edits from
    /// `term`'s: Levenshtein's distance over scalar values, at most
    /// [`MAX_EDIT_DISTANCE`].
    Fuzzy {
        /// The word the terms found are near.
        term: String,
        /// The most insertions, deletions and substitutions of one scalar
        /// value between it and a term found.
        distance: u8,
    },
    /// On each page where every operand has a match, one match holding every
    /// operand's words on that page.
    And(Vec<Query>),
    /// Every operand's matches.
    Or(Vec<Query>),
    /// The matches of `include` on pages where `exclude` has none.
    Not {
        /// What is found.
        include: Box<Query>,
        /// What a page must not hold for a match of `include` on it to count.
        exclude: Box<Query>,
    },
    /// Each match of `left` with the nearest match of `right` in its run, at
    /// most `within` positions from it on either side.
    Near {
        /// The matches each hit starts from.
        left: Box<Query>,
        /// The matches looked for beside each of them.
        right: Box<Query>,
        /// The most positions between a word of one and a word of the other,
        /// at most [`MAX_PROXIMITY`].
        within: u32,
    },
}

/// Why [`TextIndex::query`] refused a query; a refused query reads nothing.
///
/// What somebody typed may be no question, and is no answer of nothing then:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "A late rate is charged.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Appeals are heard in March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "No appeal after the first of April.");
/// # });
/// # let appeals = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexOptions, Query, QueryError, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let typed = "water rates".to_owned();
/// let refused = index.query(&Query::Term(typed.clone()));
/// assert_eq!(refused, Err(QueryError::NotOneWord(typed.clone())));
/// // Its words are one each, and make a phrase.
/// let words = typed.split(' ').map(str::to_owned).collect();
/// assert_eq!(index.query(&Query::Phrase(words))?.len(), 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum QueryError {
    /// A string the query holds folds to no word or to more than one: the
    /// string as the query gives it.
    ///
    /// Remedy: give one word to each term, and several as a `Query::Phrase`.
    NotOneWord(String),
    /// A number the query states is past its cap: a `Near`'s `within` past
    /// [`MAX_PROXIMITY`], or a `Fuzzy` term's distance past
    /// [`MAX_EDIT_DISTANCE`].
    ///
    /// Remedy: state a smaller number.
    OverCap {
        /// The number the query states.
        asked: u32,
        /// The cap it is past.
        cap: u32,
    },
    /// An `And`, an `Or` or a `Phrase` holds nothing.
    ///
    /// Remedy: give one term at least.
    Empty,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueryError::NotOneWord(text) => {
                write!(f, "{text:?} is not one word")
            }
            QueryError::OverCap { asked, cap } => {
                write!(f, "the query asks for {asked}, past the cap of {cap}")
            }
            QueryError::Empty => write!(f, "an And, Or or Phrase holds nothing"),
        }
    }
}

impl std::error::Error for QueryError {}

/// One hit of a query: its words, on the page its first word stands on.
///
/// A line of a list of finds:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "A late rate is charged.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Appeals are heard in March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "No appeal after the first of April.");
/// # });
/// # let appeals = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexHit, IndexOptions, Query, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// index.add(&appeals)?;
/// let line = |hit: &IndexHit| {
///     let words: Vec<&str> = hit.words.iter().map(|word| word.text.as_str()).collect();
///     format!("document {}, page {}: {}", hit.document.0 + 1, hit.page + 1, words.join(" "))
/// };
/// let phrase = Query::Phrase(["in", "march"].map(str::to_owned).to_vec());
/// let listed: Vec<String> = index.query(&phrase)?.iter().map(line).collect();
/// assert_eq!(listed, ["document 1, page 1: in March", "document 2, page 1: in March"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct IndexHit {
    /// The document.
    pub document: DocumentId,
    /// The page its first word stands on, zero-based.
    pub page: u32,
    /// Its words, in position order.
    pub words: Vec<HitWord>,
}

/// One word of an [`IndexHit`], as the index's word table keeps it.
///
/// Where each word of a find is to be marked on its page:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "A late rate is charged.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Appeals are heard in March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "No appeal after the first of April.");
/// # });
/// # let appeals = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{HitWord, IndexOptions, Query, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let hits = index.query(&Query::Phrase(["due", "in"].map(str::to_owned).to_vec()))?;
/// let left = |word: &HitWord| word.quads[0].quads[0].ll.0;
/// let (due, preposition) = (&hits[0].words[0], &hits[0].words[1]);
/// assert_eq!(preposition.position, due.position + 1);
/// assert!(left(due) < left(preposition));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct HitWord {
    /// Its ordinal in the document, from 0.
    pub position: u32,
    /// The page its first glyph is on, zero-based.
    pub page: u32,
    /// Its glyphs' text as the page states it — a hyphen a join removed left
    /// out.
    pub text: String,
    /// Each page it lies on, with a quad for each line there, as a search hit
    /// over the same glyphs is boxed.
    pub quads: Vec<PageQuads>,
}

/// `word` as a hit carries it.
fn hit_word(word: IndexedWord) -> HitWord {
    HitWord {
        position: word.position,
        page: word.page,
        text: word.text,
        quads: word.quads,
    }
}

/// A query checked, its strings folded into terms.
enum Plan {
    Term(String),
    Phrase(Vec<String>),
    Fuzzy(String, u8),
    And(Vec<Plan>),
    Or(Vec<Plan>),
    Not(Box<Plan>, Box<Plan>),
    Near(Box<Plan>, Box<Plan>, u32),
}

/// `query` checked against the caps and its strings folded by `search`.
fn plan(query: &Query, search: &SearchOptions) -> Result<Plan, QueryError> {
    Ok(match query {
        Query::Term(text) => Plan::Term(term(text, search)?),
        Query::Phrase(words) => {
            if words.is_empty() {
                return Err(QueryError::Empty);
            }
            Plan::Phrase(
                words
                    .iter()
                    .map(|word| term(word, search))
                    .collect::<Result<_, _>>()?,
            )
        }
        Query::Fuzzy {
            term: text,
            distance,
        } => {
            if *distance > MAX_EDIT_DISTANCE {
                return Err(QueryError::OverCap {
                    asked: u32::from(*distance),
                    cap: u32::from(MAX_EDIT_DISTANCE),
                });
            }
            Plan::Fuzzy(term(text, search)?, *distance)
        }
        Query::And(operands) => Plan::And(plans(operands, search)?),
        Query::Or(operands) => Plan::Or(plans(operands, search)?),
        Query::Not { include, exclude } => Plan::Not(
            Box::new(plan(include, search)?),
            Box::new(plan(exclude, search)?),
        ),
        Query::Near {
            left,
            right,
            within,
        } => {
            if *within > MAX_PROXIMITY {
                return Err(QueryError::OverCap {
                    asked: *within,
                    cap: MAX_PROXIMITY,
                });
            }
            Plan::Near(
                Box::new(plan(left, search)?),
                Box::new(plan(right, search)?),
                *within,
            )
        }
    })
}

/// Each of `operands` planned, of which there must be one or more.
fn plans(operands: &[Query], search: &SearchOptions) -> Result<Vec<Plan>, QueryError> {
    if operands.is_empty() {
        return Err(QueryError::Empty);
    }
    operands
        .iter()
        .map(|operand| plan(operand, search))
        .collect()
}

/// The term `text` folds to: its one word, the segment between two UAX #29
/// boundaries of the folded text that holds a letter or a digit.
fn term(text: &str, search: &SearchOptions) -> Result<String, QueryError> {
    let folded = search.fold(text);
    let boundaries = word_boundaries(&folded);
    let mut words = boundaries
        .windows(2)
        .filter_map(|pair| match *pair {
            [start, end] => folded.get(start..end),
            _ => None,
        })
        .filter(|segment| is_word(segment));
    match (words.next(), words.next()) {
        (Some(word), None) => Ok(word.to_string()),
        _ => Err(QueryError::NotOneWord(text.to_string())),
    }
}

/// A set of word positions of one document, sorted and never empty. The
/// derived order is the order hits come in: by document, then by the words
/// compared as sorted lists, so by the first word's page and position.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Match {
    document: u32,
    words: Vec<u32>,
}

impl Match {
    /// Its first word's position.
    fn first(&self) -> u32 {
        self.words.first().copied().unwrap_or(0)
    }

    /// Its last word's position.
    fn last(&self) -> u32 {
        self.words.last().copied().unwrap_or(0)
    }
}

/// A page of one document, as `(document, page)`, with the words of the
/// matches on it, sorted.
type OnPage = ((u32, u32), Vec<u32>);

/// The fewest positions between a word of `one` and a word of `other`, both
/// sorted, or `None` where they share a word.
fn distance(one: &[u32], other: &[u32]) -> Option<u32> {
    let (mut i, mut j) = (0usize, 0usize);
    let mut least = u32::MAX;
    while let (Some(&x), Some(&y)) = (one.get(i), other.get(j)) {
        if x == y {
            return None;
        }
        if x < y {
            least = least.min(y - x);
            i += 1;
        } else {
            least = least.min(x - y);
            j += 1;
        }
    }
    Some(least)
}

/// `one` and `other`, each sorted and free of repeats, merged into one list
/// that is too: a match both hold is kept once.
fn merge(one: Vec<Match>, other: Vec<Match>) -> Vec<Match> {
    let mut out = Vec::with_capacity(one.len() + other.len());
    let mut one = one.into_iter().peekable();
    let mut other = other.into_iter().peekable();
    loop {
        let next = match (one.peek(), other.peek()) {
            (Some(a), Some(b)) => match a.cmp(b) {
                std::cmp::Ordering::Less => one.next(),
                std::cmp::Ordering::Greater => other.next(),
                std::cmp::Ordering::Equal => {
                    other.next();
                    one.next()
                }
            },
            (Some(_), None) => one.next(),
            (None, Some(_)) => other.next(),
            (None, None) => break,
        };
        out.extend(next);
    }
    out
}

impl TextIndex {
    /// The hits of `query`, in document, page and position order: each the
    /// words of one match (see the module documentation of `text_index`'s
    /// queries), on the page its first word stands on, each word with its
    /// page, its text as the page states it and its quads.
    ///
    /// # Errors
    ///
    /// [`QueryError::NotOneWord`] for a string that folds to no word or to
    /// more than one, [`QueryError::OverCap`] for a `Near` past
    /// [`MAX_PROXIMITY`] or a `Fuzzy` term past [`MAX_EDIT_DISTANCE`], and
    /// [`QueryError::Empty`] for an `And`, `Or` or `Phrase` that holds
    /// nothing; a refused query reads nothing.
    pub fn query(&self, query: &Query) -> Result<Vec<IndexHit>, QueryError> {
        self.answer(query, &mut 0)
    }

    /// [`TextIndex::query`], counting: the answer, and what answering did
    /// ([`Stats`]) — each prefix of the dictionary an error-tolerant term's
    /// walk entered (`fuzzy_prefixes`). The answer is the one
    /// [`TextIndex::query`] gives, hit for hit.
    pub fn query_counted(&self, query: &Query) -> (Result<Vec<IndexHit>, QueryError>, Stats) {
        let mut entered = 0u64;
        let answer = self.answer(query, &mut entered);
        let work = stats::begin();
        work.add(Counter::FuzzyPrefixes, entered);
        (answer, work.stats())
    }

    /// `query` answered; the prefixes each fuzzy walk entered counted into
    /// `entered`.
    fn answer(&self, query: &Query, entered: &mut u64) -> Result<Vec<IndexHit>, QueryError> {
        let plan = plan(query, &self.options.search)?;
        Ok(self
            .evaluate(&plan, entered)
            .iter()
            .filter_map(|found| self.hit(found))
            .collect())
    }

    /// The matches of `plan`, sorted and free of repeats; the prefixes each
    /// fuzzy walk entered counted into `entered`.
    fn evaluate(&self, plan: &Plan, entered: &mut u64) -> Vec<Match> {
        match plan {
            Plan::Term(term) => self
                .dictionary
                .postings(term)
                .iter()
                .map(|entry| Match {
                    document: entry.document,
                    words: vec![entry.position],
                })
                .collect(),
            Plan::Phrase(terms) => self.phrase(terms),
            Plan::Fuzzy(term, distance) => {
                fuzzy::postings(&self.dictionary, term, *distance, entered)
                    .into_iter()
                    .map(|entry| Match {
                        document: entry.document,
                        words: vec![entry.position],
                    })
                    .collect()
            }
            Plan::And(operands) => {
                let operands: Vec<Vec<Match>> = operands
                    .iter()
                    .map(|operand| self.evaluate(operand, entered))
                    .collect();
                self.and(operands)
            }
            Plan::Or(operands) => operands
                .iter()
                .map(|operand| self.evaluate(operand, entered))
                .fold(Vec::new(), merge),
            Plan::Not(include, exclude) => {
                let include = self.evaluate(include, entered);
                self.not(include, &self.evaluate(exclude, entered))
            }
            Plan::Near(left, right, within) => {
                let left = self.evaluate(left, entered);
                self.near(&left, &self.evaluate(right, entered), *within)
            }
        }
    }

    /// The page `found`'s first word stands on.
    fn page_of(&self, found: &Match) -> Option<u32> {
        self.documents
            .get(found.document as usize)?
            .page(found.first() as usize)
    }

    /// The run every one of `words` of `document` is in, or `None` where they
    /// are in more than one. Runs never fall as positions rise, so the first
    /// word's and the last's decide.
    fn run_of(&self, document: u32, words: &[u32]) -> Option<u32> {
        let table = self.documents.get(document as usize)?;
        let first = table.get(*words.first()? as usize)?.run;
        let last = table.get(*words.last()? as usize)?.run;
        (first == last).then_some(first)
    }

    /// A phrase's matches: the first word's postings walked with each other
    /// word's, the `i`-th list read at its entry `i` positions on, every list
    /// once; a match where every word stands in place, all in one run.
    fn phrase(&self, terms: &[String]) -> Vec<Match> {
        let lists: Vec<&[Entry]> = terms
            .iter()
            .map(|term| self.dictionary.postings(term))
            .collect();
        let Some((first, rest)) = lists.split_first() else {
            return Vec::new();
        };
        let mut cursors = vec![0usize; rest.len()];
        let mut out = Vec::new();
        'entries: for entry in *first {
            let mut words = Vec::with_capacity(terms.len());
            words.push(entry.position);
            for (offset, (list, cursor)) in rest.iter().zip(cursors.iter_mut()).enumerate() {
                let Some(position) = u32::try_from(offset + 1)
                    .ok()
                    .and_then(|offset| entry.position.checked_add(offset))
                else {
                    continue 'entries;
                };
                let wanted = Entry {
                    document: entry.document,
                    position,
                };
                while list.get(*cursor).is_some_and(|at| *at < wanted) {
                    *cursor += 1;
                }
                if list.get(*cursor) != Some(&wanted) {
                    continue 'entries;
                }
                words.push(position);
            }
            if self.run_of(entry.document, &words).is_some() {
                out.push(Match {
                    document: entry.document,
                    words,
                });
            }
        }
        out
    }

    /// `matches` gathered by page: each page they stand on, by document, with
    /// every word of the matches on it, sorted, in page order.
    fn by_page(&self, matches: Vec<Match>) -> Vec<OnPage> {
        let mut out: Vec<OnPage> = Vec::new();
        for found in matches {
            let Some(page) = self.page_of(&found) else {
                continue;
            };
            let key = (found.document, page);
            match out.last_mut() {
                Some((last, words)) if *last == key => words.extend(found.words),
                _ => out.push((key, found.words)),
            }
        }
        for (_, words) in &mut out {
            words.sort_unstable();
            words.dedup();
        }
        out
    }

    /// `And`: each operand's matches gathered by page and walked together, a
    /// match on each page every operand has one on.
    fn and(&self, operands: Vec<Vec<Match>>) -> Vec<Match> {
        let pages: Vec<Vec<OnPage>> = operands
            .into_iter()
            .map(|matches| self.by_page(matches))
            .collect();
        let Some((first, rest)) = pages.split_first() else {
            return Vec::new();
        };
        let mut cursors = vec![0usize; rest.len()];
        let mut out = Vec::new();
        'pages: for (key, words) in first {
            let mut all = words.clone();
            for (list, cursor) in rest.iter().zip(cursors.iter_mut()) {
                while list.get(*cursor).is_some_and(|(at, _)| at < key) {
                    *cursor += 1;
                }
                match list.get(*cursor) {
                    Some((at, more)) if at == key => all.extend_from_slice(more),
                    _ => continue 'pages,
                }
            }
            all.sort_unstable();
            all.dedup();
            out.push(Match {
                document: key.0,
                words: all,
            });
        }
        out
    }

    /// `Not`: the matches of `include` on pages no match of `exclude` is on.
    fn not(&self, include: Vec<Match>, exclude: &[Match]) -> Vec<Match> {
        let mut pages: Vec<(u32, u32)> = exclude
            .iter()
            .filter_map(|found| Some((found.document, self.page_of(found)?)))
            .collect();
        pages.dedup();
        let mut cursor = 0usize;
        let mut out = Vec::with_capacity(include.len());
        for found in include {
            let Some(page) = self.page_of(&found) else {
                continue;
            };
            let key = (found.document, page);
            while pages.get(cursor).is_some_and(|at| *at < key) {
                cursor += 1;
            }
            if pages.get(cursor) != Some(&key) {
                out.push(found);
            }
        }
        out
    }

    /// `Near`: for each match of `left` in one run, the nearest match of
    /// `right` in that run sharing none of its words, within `within`
    /// positions of it, the earlier on a tie, merged with it.
    ///
    /// A match of `right` that comes within `within` of one of `left` has a
    /// word at most `within` from it, so it starts no later than `within`
    /// past the left match's last word and no earlier than `within` and the
    /// widest match of `right` before its first: the matches read for each
    /// are those, found by a binary search of the sorted list.
    fn near(&self, left: &[Match], right: &[Match], within: u32) -> Vec<Match> {
        let widest = right
            .iter()
            .map(|found| found.last() - found.first())
            .max()
            .unwrap_or(0);
        let mut out = Vec::new();
        for found in left {
            let Some(run) = self.run_of(found.document, &found.words) else {
                continue;
            };
            let from = found.first().saturating_sub(within.saturating_add(widest));
            let to = found.last().saturating_add(within);
            let start = right
                .partition_point(|other| (other.document, other.first()) < (found.document, from));
            let mut best: Option<(u32, &Match)> = None;
            for other in right.get(start..).unwrap_or(&[]) {
                if other.document != found.document || other.first() > to {
                    break;
                }
                let Some(apart) = distance(&found.words, &other.words) else {
                    continue;
                };
                if apart > within
                    || best.is_some_and(|(nearest, _)| nearest <= apart)
                    || self.run_of(other.document, &other.words) != Some(run)
                {
                    continue;
                }
                best = Some((apart, other));
            }
            if let Some((_, other)) = best {
                let mut words = found.words.clone();
                words.extend_from_slice(&other.words);
                words.sort_unstable();
                words.dedup();
                out.push(Match {
                    document: found.document,
                    words,
                });
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// `found` read out of the word tables as a hit.
    fn hit(&self, found: &Match) -> Option<IndexHit> {
        let document = DocumentId(found.document);
        let words = found
            .words
            .iter()
            .map(|&position| self.word(document, position).map(hit_word))
            .collect::<Option<Vec<HitWord>>>()?;
        let page = words.first()?.page;
        Some(IndexHit {
            document,
            page,
            words,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The distance between two matches is the fewest positions between a
    /// word of each, either side, and none where they share a word.
    #[test]
    fn the_distance_between_two_matches_is_their_nearest_words() {
        assert_eq!(distance(&[4], &[9]), Some(5));
        assert_eq!(distance(&[9], &[4]), Some(5));
        assert_eq!(distance(&[1, 2, 3], &[7, 8]), Some(4));
        assert_eq!(distance(&[3, 20], &[10]), Some(7));
        assert_eq!(distance(&[3, 20], &[18, 40]), Some(2));
        assert_eq!(distance(&[3, 5], &[4]), Some(1));
        assert_eq!(distance(&[3, 5], &[5, 6]), None);
        assert_eq!(distance(&[7], &[7]), None);
    }

    /// Two sorted lists merge into one, sorted, a match both hold kept once.
    #[test]
    fn a_merge_keeps_the_order_and_each_match_once() {
        let at = |document: u32, words: &[u32]| Match {
            document,
            words: words.to_vec(),
        };
        let one = vec![at(0, &[1]), at(0, &[4, 5]), at(1, &[0])];
        let other = vec![at(0, &[1, 2]), at(0, &[4, 5]), at(2, &[3])];
        assert_eq!(
            merge(one, other),
            [
                at(0, &[1]),
                at(0, &[1, 2]),
                at(0, &[4, 5]),
                at(1, &[0]),
                at(2, &[3])
            ]
        );
    }

    /// A string is one word whatever space or punctuation stands beside it,
    /// in the index's fold; two words, or none, are refused.
    #[test]
    fn a_term_is_the_one_word_its_string_folds_to() {
        let search = SearchOptions::default();
        assert_eq!(term("Fox", &search), Ok("fox".to_string()));
        assert_eq!(term(" fox, ", &search), Ok("fox".to_string()));
        assert_eq!(term("can't", &search), Ok("can't".to_string()));
        assert_eq!(term("3.14", &search), Ok("3.14".to_string()));
        assert_eq!(
            term("the fox", &search),
            Err(QueryError::NotOneWord("the fox".to_string()))
        );
        assert_eq!(
            term("--", &search),
            Err(QueryError::NotOneWord("--".to_string()))
        );
        assert_eq!(
            term("", &search),
            Err(QueryError::NotOneWord(String::new()))
        );
        let unaccented = SearchOptions {
            diacritic_insensitive: true,
            ..SearchOptions::default()
        };
        assert_eq!(
            term("R\u{e9}sum\u{e9}", &unaccented),
            Ok("resume".to_string())
        );
    }
}
