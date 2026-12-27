//! A full-text index over many documents (`docs/design/text-index.md`,
//! ROADMAP row FT-22): built once, a document at a time, from the words of
//! the text a document search reads, and asked where each term stands.
//!
//! Feature documentation: `docs/features/content-and-text.md`, "The text
//! index".
//!
//! # What is indexed
//!
//! The text is the document search's ([`crate::Document::search`]) over the
//! page text alone, read with the same keep- options and fold: each page's
//! `Page::text` in logical order (ruling 14), a line joined to the next by a
//! space or rejoined at a hyphen, across blocks and pages unless a keep-
//! option puts a boundary there. One walk of it serves the search and the
//! index (`document_search::Walk`), so the two read the same text.
//!
//! - **A word** is a segment of that text between two UAX #29 boundaries,
//!   computed a chunk at a time as the search computes them, that holds a
//!   letter or a digit — the segments `TextLine::words` keeps. The spaces and
//!   the punctuation between words take no position.
//! - **A term** is a word in the search's fold: lower-cased unless case is
//!   significant, its diacritics removed where they are not.
//! - **A position** is a word's ordinal in its document, from 0, over every
//!   page. A word a hyphen join mends across a line or a page is one word at
//!   one position.
//! - **A run** is a stretch no boundary cuts — a line with `keep_lines`, a
//!   block with `keep_paragraphs`, otherwise the whole document — counted from
//!   0 in each document.
//! - **A word's place**, in its document's word table: its page (its first
//!   glyph's), its run, a quad for each line it lies on — the quad a search
//!   hit over the same glyphs carries — and its text as the page states it.
//!
//! # The build
//!
//! A document's words are read whole, then sorted by term once and merged
//! into the dictionary, a trie in which a term costs its length in nodes
//! (`postings`). A document no password has opened is refused as
//! [`IndexError::Unreadable`] and one of more than [`MAX_DOCUMENT_WORDS`]
//! words as [`IndexError::TooManyWords`], and either leaves the index as it
//! was (ruling 10). [`TextIndex::add_counted`] counts what an addition did:
//! the page count, each page's lookup and text, and each word read
//! (`index_words`), posting written (`index_postings`) and dictionary node
//! entered (`index_term_steps`) — at most `2W + C` of the last three for a
//! document of `W` words of `C` scalar values.
//!
//! # Queries
//!
//! A [`Query`] is a typed value — a term, a phrase, AND, OR, NOT and
//! proximity — answered by [`TextIndex::query`] as [`IndexHit`]s in
//! document, page and position order, each the words of one match with the
//! boxes the word table keeps (`query`). A `Near` past [`MAX_PROXIMITY`]
//! positions is refused as [`QueryError::OverCap`].
//!
//! An error-tolerant term, [`Query::Fuzzy`], finds every term within an edit
//! distance of up to [`MAX_EDIT_DISTANCE`], by a Levenshtein automaton walked
//! over the trie that enters only the prefixes it can still accept (`fuzzy`);
//! [`TextIndex::query_counted`] counts each prefix the walk entered
//! (`fuzzy_prefixes`).

mod fuzzy;
mod postings;
mod query;

use std::fmt;

use tinker_pdf_content::SearchOptions;

use crate::document_search::{self, DocumentSearchOptions, Walk, WalkedWord};
use crate::stats::{self, Counter};
use crate::{Document, PageQuads, SearchSources, Stats, UnsearchedReason};

use postings::{Dictionary, Reading, WordTable};

pub use fuzzy::MAX_EDIT_DISTANCE;
pub use query::{HitWord, IndexHit, Query, QueryError, MAX_PROXIMITY};

/// The most words one document may bring to an index: 2^22, about ten
/// thousand pages of dense prose, whose word table and postings take a few
/// hundred megabytes. A document of more is refused whole
/// ([`IndexError::TooManyWords`]) rather than indexed in part, which would
/// answer every later word as absent.
///
/// A bound on memory: a word costs its posting, its place in its word table
/// and its quads, about a hundred bytes, read whole before the document is
/// added and held as long as the index.
///
/// | | Words |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 4 194 304 |
/// | Any other fixture here: `tests/text_index.rs`'s indexed documents | under 100 each |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4 194 304** |
///
/// The three zeros are facts about what those paths do: none of them builds
/// an index, which only a caller adds a document to.
///
/// How much of that a document is, for a caller who decides what goes into an
/// index:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water are due in March.");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexOptions, TextIndex, MAX_DOCUMENT_WORDS};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// let added = index.add(&rates)?;
/// let words = index.word_count(added).ok_or("it was added")?;
/// assert_eq!(words, 7);
/// // More than half a million documents of this length are as long as one may be.
/// assert!(MAX_DOCUMENT_WORDS / 7 > 500_000);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_DOCUMENT_WORDS: usize = 1 << 22;

/// How a [`TextIndex`] reads its documents: the fold its terms are in, and how
/// the lines it reads are joined — the fields of [`DocumentSearchOptions`]
/// that decide a document search's text, read exactly as a search reads them.
///
/// [`SearchOptions::whole_word`] is ignored: every term is a whole word.
///
/// An index that tells a name from a word reads its documents as a search with
/// the same options does:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "May the board write to May?");
/// # });
/// # let letter = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{IndexOptions, SearchOptions, TextIndex};
///
/// let search = SearchOptions { case_sensitive: true, ..SearchOptions::default() };
/// let options = IndexOptions { search, ..IndexOptions::default() };
/// let mut index = TextIndex::new(&options);
/// index.add(&letter)?;
/// assert_eq!((index.postings("May").len(), index.postings("may").len()), (2, 0));
/// assert_eq!(letter.search("May", &options.search_options()).count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexOptions {
    /// The fold: case and diacritics, as a search reads them.
    pub search: SearchOptions,
    /// Every line's end is a boundary, and each line is read as drawn.
    pub keep_lines: bool,
    /// Every block's end, and so every page's, is a boundary.
    pub keep_paragraphs: bool,
    /// No line is rejoined at a hyphen, and a soft hyphen is a character
    /// like any other.
    pub keep_hyphens: bool,
}

impl IndexOptions {
    /// The document search's options that read the same text: its page text
    /// alone, its fold and its joins.
    #[must_use]
    pub fn search_options(&self) -> DocumentSearchOptions {
        DocumentSearchOptions {
            search: SearchOptions {
                whole_word: false,
                ..self.search
            },
            keep_lines: self.keep_lines,
            keep_paragraphs: self.keep_paragraphs,
            keep_hyphens: self.keep_hyphens,
            sources: SearchSources::PAGES,
        }
    }
}

/// A document's place in a [`TextIndex`]: its ordinal among the documents
/// added, from 0.
///
/// A caller has its own list of the documents, in the order that they went in:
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
/// use tinker_pdf::{DocumentId, IndexOptions, TextIndex};
///
/// let names = ["rates.pdf", "appeals.pdf"];
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let last: DocumentId = index.add(&appeals)?;
/// assert_eq!(last, DocumentId(1));
/// let of = |word: &str| index.postings(word).first().map(|one| names[one.document.0 as usize]);
/// assert_eq!(of("heard"), Some("appeals.pdf"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(pub u32);

/// Why [`TextIndex::add`] refused a document. A refused document leaves the
/// index as it was.
///
/// A document that is locked goes into no index, and what is in one stays:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates for water");
/// # });
/// # let rates = tinker_pdf::Document::open(builder.finish())?;
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let locked = tinker_pdf::Document::open(std::fs::read(path)?)?;
/// use tinker_pdf::{IndexError, IndexOptions, TextIndex, UnsearchedReason};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let why = UnsearchedReason::PasswordRequired;
/// assert_eq!(index.add(&locked), Err(IndexError::Unreadable(why)));
/// assert_eq!(index.documents(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum IndexError {
    /// It cannot be read, for the reason a document search names: no
    /// password has opened it, or its encryption is a handler this build does
    /// not implement.
    Unreadable(UnsearchedReason),
    /// It holds more than [`MAX_DOCUMENT_WORDS`] words.
    ///
    /// Remedy: raise `search.max_document_words`, of `OpenOptions::limits`, or
    /// split the document, and add each part by itself.
    TooManyWords,
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IndexError::Unreadable(reason) => {
                write!(f, "the document cannot be read: {reason:?}")
            }
            IndexError::TooManyWords => {
                f.write_str("the document holds more words than an index takes from one document")
            }
        }
    }
}

impl std::error::Error for IndexError {}

/// One posting: a word of a document, by the page it stands on and its
/// position.
///
/// Which pages have a word, each once:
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
/// use tinker_pdf::{IndexOptions, Posting, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// index.add(&appeals)?;
/// let place = |one: &Posting| (one.document.0, one.page);
/// let mut pages: Vec<(u32, u32)> = index.postings("March").iter().map(place).collect();
/// pages.dedup();
/// assert_eq!(pages, [(0, 0), (1, 0)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Posting {
    /// The document.
    pub document: DocumentId,
    /// The page the word's first glyph is on, zero-based.
    pub page: u32,
    /// The word's ordinal in the document, from 0.
    pub position: u32,
}

/// One word of a document as its index keeps it.
///
/// What stands round a word that was found, without a look at the document:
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
/// use tinker_pdf::{IndexOptions, IndexedWord, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// let rates = index.add(&rates)?;
/// let at = index.postings("due").first().ok_or("it is there")?.position;
/// let around = (at - 1..=at + 2).filter_map(|position| index.word(rates, position));
/// let text: Vec<String> = around.map(|word: IndexedWord| word.text).collect();
/// assert_eq!(text, ["are", "due", "in", "March"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedWord {
    /// Its ordinal in the document, from 0.
    pub position: u32,
    /// The page its first glyph is on, zero-based.
    pub page: u32,
    /// The run it is in, from 0: a stretch of the document's text no boundary
    /// the index's options put cuts.
    pub run: u32,
    /// Its glyphs' text as the page states it — a hyphen a join removed left
    /// out.
    pub text: String,
    /// Each page it lies on, with a quad for each line there, as a search hit
    /// over the same glyphs is boxed: two pages for a word a hyphen join mends
    /// across a page break.
    pub quads: Vec<PageQuads>,
}

/// A full-text index over many documents (see the module documentation of
/// `text_index`): built a document at a time with [`TextIndex::add`], each
/// word posted under its term in a sorted dictionary.
///
/// Plain vectors, ordered throughout and never hashed, so an index built from
/// the same documents is the same on every target; `Send` and `Sync`, so one
/// built index answers from several threads.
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
/// use tinker_pdf::{IndexOptions, TextIndex};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// let (first, second) = (index.add(&rates)?, index.add(&appeals)?);
/// assert_eq!((index.documents(), index.word_count(first)), (2, Some(12)));
/// // Capitals and small letters are one word, unless the options say otherwise.
/// assert!(!index.options().search.case_sensitive);
/// let hits: Vec<_> = index.postings("march").iter().map(|one| one.document).collect();
/// assert_eq!(hits, [first, second]);
/// let word = index.word(second, 0).ok_or("its first word")?;
/// assert_eq!((word.text.as_str(), word.page), ("Appeals", 0));
/// // What there is to ask for, for a reader who has typed two letters.
/// let begun: Vec<String> =
///     index.terms().into_iter().filter(|term| term.starts_with("ap")).collect();
/// assert_eq!(begun, ["appeal", "appeals", "april"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A question about more than one word, and one that forgives a slip:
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
/// let (first, second) = (index.add(&rates)?, index.add(&appeals)?);
/// let word = |word: &str| Query::Term(word.to_owned());
/// let not_there =
///     Query::Not { include: Box::new(word("March")), exclude: Box::new(word("water")) };
/// let hits = index.query(&not_there)?;
/// assert_eq!((hits.len(), hits[0].document), (1, second));
/// let slip = Query::Fuzzy { term: "watre".to_owned(), distance: 2 };
/// assert_eq!(index.query(&slip)?[0].document, first);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// And what it took, for a caller who measures it:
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
/// let (added, stats) = index.add_counted(&rates);
/// assert!(added.is_ok());
/// assert_eq!((stats.index_words, stats.index_postings), (12, 12));
/// let slip = Query::Fuzzy { term: "charegd".to_owned(), distance: 2 };
/// let (hits, stats) = index.query_counted(&slip);
/// assert_eq!(hits?.len(), 1);
/// assert!(stats.fuzzy_prefixes > 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct TextIndex {
    options: IndexOptions,
    dictionary: Dictionary,
    /// Each document's word table, by its id.
    documents: Vec<WordTable>,
}

impl TextIndex {
    /// An empty index that reads its documents as `options` say.
    #[must_use]
    pub fn new(options: &IndexOptions) -> TextIndex {
        TextIndex {
            options: *options,
            dictionary: Dictionary::default(),
            documents: Vec::new(),
        }
    }

    /// The options the index reads its documents with.
    #[must_use]
    pub fn options(&self) -> &IndexOptions {
        &self.options
    }

    /// Adds `document`'s words, and hands back its id, the next in order.
    ///
    /// # Errors
    ///
    /// [`IndexError::Unreadable`] for a document no password has opened or
    /// encrypted with a handler this build does not implement, and
    /// [`IndexError::TooManyWords`] for one of more than
    /// [`MAX_DOCUMENT_WORDS`] words; either leaves the index unchanged.
    pub fn add(&mut self, document: &Document) -> Result<DocumentId, IndexError> {
        self.add_reading(document, false).0
    }

    /// [`TextIndex::add`], counting: the answer, and what adding the document
    /// did ([`Stats`]) — the page count, each page's lookup and text, and the
    /// words read, the postings written and the dictionary's nodes entered.
    /// The index is the one [`TextIndex::add`] builds, to the posting.
    pub fn add_counted(&mut self, document: &Document) -> (Result<DocumentId, IndexError>, Stats) {
        self.add_reading(document, true)
    }

    /// How many documents the index holds.
    #[must_use]
    pub fn documents(&self) -> u32 {
        u32::try_from(self.documents.len()).unwrap_or(u32::MAX)
    }

    /// How many words `document` brought, or `None` where the index holds no
    /// such document.
    #[must_use]
    pub fn word_count(&self, document: DocumentId) -> Option<u32> {
        let table = self.documents.get(document.0 as usize)?;
        u32::try_from(table.len()).ok()
    }

    /// The word at `position` of `document`, as its word table keeps it.
    #[must_use]
    pub fn word(&self, document: DocumentId, position: u32) -> Option<IndexedWord> {
        let table = self.documents.get(document.0 as usize)?;
        let placed = table.get(position as usize)?;
        let mut quads: Vec<PageQuads> = Vec::new();
        for &(page, quad) in placed.quads {
            match quads.last_mut() {
                Some(last) if last.page == page => last.quads.push(quad),
                _ => quads.push(PageQuads {
                    page,
                    quads: vec![quad],
                }),
            }
        }
        Some(IndexedWord {
            position,
            page: placed.page,
            run: placed.run,
            text: placed.text.to_string(),
            quads,
        })
    }

    /// Where the term `word` folds to stands — `word` folded as the index
    /// folded its terms — in document and position order: empty where it is
    /// no term of the index, as text that folds to no word, or to more than
    /// one, is none.
    #[must_use]
    pub fn postings(&self, word: &str) -> Vec<Posting> {
        let term = self.options.search.fold(word);
        self.dictionary
            .postings(&term)
            .iter()
            .filter_map(|entry| {
                let page = self
                    .documents
                    .get(entry.document as usize)?
                    .page(entry.position as usize)?;
                Some(Posting {
                    document: DocumentId(entry.document),
                    page,
                    position: entry.position,
                })
            })
            .collect()
    }

    /// Every term of the index, in the dictionary's order: by scalar value,
    /// which is `str`'s.
    #[must_use]
    pub fn terms(&self) -> Vec<String> {
        self.dictionary
            .terms()
            .into_iter()
            .map(|(term, _)| term)
            .collect()
    }

    /// Reads `document` whole, then adds it; what it did, counted where asked.
    fn add_reading(
        &mut self,
        document: &Document,
        counting: bool,
    ) -> (Result<DocumentId, IndexError>, Stats) {
        if let Some(reason) = document_search::unreadable(document) {
            return (Err(IndexError::Unreadable(reason)), Stats::default());
        }
        let mut walk = Walk::new(document, &self.options.search_options(), counting);
        let mut reading = Reading::default();
        let mut too_many = false;
        let most = document.limits().search.max_document_words;
        let mut each = |word: WalkedWord<'_>| {
            if reading.len() >= most {
                too_many = true;
                return false;
            }
            reading.push(&word);
            true
        };
        while walk.next_chunk(&mut each) {}
        let read = reading.len() as u64 + u64::from(too_many);
        let (answer, postings, steps) = if too_many {
            (Err(IndexError::TooManyWords), 0, 0)
        } else {
            let id = u32::try_from(self.documents.len()).unwrap_or(u32::MAX);
            let (table, postings, steps) = reading.add(id, &mut self.dictionary);
            self.documents.push(table);
            (Ok(DocumentId(id)), postings, steps)
        };
        if !counting {
            return (answer, Stats::default());
        }
        let work = stats::begin();
        work.add(Counter::IndexWords, read);
        work.add(Counter::IndexPostings, postings);
        work.add(Counter::IndexTermSteps, steps);
        (answer, walk.stats() + work.stats())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An index is shared between threads once built.
    #[test]
    fn an_index_is_send_and_sync() {
        fn shared<T: Send + Sync>() {}
        shared::<TextIndex>();
    }

    /// The options read the search's page text alone, whole word or not.
    #[test]
    fn the_options_are_a_searchs_over_the_page_text() {
        let options = IndexOptions {
            search: SearchOptions {
                whole_word: true,
                case_sensitive: true,
                ..SearchOptions::default()
            },
            keep_paragraphs: true,
            ..IndexOptions::default()
        };
        let search = options.search_options();
        assert_eq!(search.sources, SearchSources::PAGES);
        assert!(!search.search.whole_word);
        assert!(search.search.case_sensitive);
        assert!(search.keep_paragraphs && !search.keep_lines && !search.keep_hyphens);
    }
}
