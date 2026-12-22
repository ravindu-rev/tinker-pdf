# A multi-document full-text index

FT-21's document search reads a document's pages each time it runs
([document-search](document-search.md)). This design fixes an index built once
over many documents and asked many questions (ROADMAP row FT-22): its terms
are the words of the text the document search reads, folded as the search
folds them; its postings say where each word stands; and its queries are typed
values — terms, phrases, AND, OR, NOT, proximity and terms within an edit
distance — answered by merging sorted lists and, for an error-tolerant term,
by a Levenshtein automaton walked over the dictionary. The build and the
fuzzy walk are counted in MS-01's tally, so that a guard holds each to its
bound on every target.

## Scope

- **What is indexed** (FT-22.2): the words of each document's joined page
  text, their positions, and the boxes a hit carries.
- **The dictionary and the postings** (FT-22.2), and the counted build.
- **The query value** (FT-22.3, FT-22.4): its operators, what a hit is for
  each, the order hits come in, and the caps on distance and proximity.
- **The error-tolerant walk** (FT-22.4) and its counted bound.
- **The suite over the committed fixtures**, the fingerprint and the speed
  rows (FT-22.5, FT-22.6).

## Non-goals

- **A stored index format.** The index lives in memory and is built from the
  documents each run; a format on disk would be a public commitment of its
  own, and a later row if one is wanted.
- **Ranking by relevance.** Hits come in document, page and position order, a
  total order every target reproduces (ruling 4); a score would need weights
  this repository has no evidence to choose.
- **A query string syntax.** A query is a typed value. A string language is a
  user-visible commitment, as H-17's pattern syntax is for FT-20, and a later
  row if one is wanted.
- **The document search's other sources** — annotations, form values,
  outline titles, attachments' names — and attached documents: a source's text
  stands on no page position a hit could box, and an attached PDF is a
  document a caller adds itself.
- **Another reading order.** The text is `Page::text`'s, as FT-21 reads it.

## Design

### What is indexed

`TextIndex::new(&IndexOptions)` makes an empty index and
`TextIndex::add(&mut self, &Document) -> Result<DocumentId, IndexError>`
adds one document; `DocumentId`s count from 0 in the order added.
`IndexOptions { search: SearchOptions, keep_lines, keep_paragraphs,
keep_hyphens }` are `DocumentSearchOptions`' fields that decide the text and
its fold, read exactly as FT-21 reads them, with `SearchOptions::whole_word`
ignored, since every term is a whole word.

- **The text** is the document search's joined text with its sources set to
  `SearchSources::PAGES`: each page's `Page::text` in logical order (ruling 14),
  line joined to line by a space or, without `keep_hyphens`, rejoined at a
  hyphen by `plain::hyphen_join`, across blocks and pages unless a keep- option
  puts a boundary there. One function reads it for both, so an index and a
  cursor built with the same options read the same text.
- **A word** is a segment of that text between two UAX #29 word boundaries
  (`word_boundaries`, computed a chunk at a time as FT-21 computes them) that
  holds a letter or a digit, the segments `TextLine::words` returns; the
  spaces and punctuation between words are not words and take no position.
- **A term** is a word folded by `SearchOptions::fold` — lower-cased unless
  case is significant, its diacritics removed where they are not — the fold
  FT-21 reads a page in, applied a unit at a time as the page's kept form is.
- **A position** is the word's ordinal in its document, from 0, counted over
  every page. A word a hyphen join mends across a line or a page is one word
  at one position.
- **A run** is FT-21's: a stretch no boundary cuts — a line with
  `keep_lines`, a block with `keep_paragraphs`, otherwise the whole document.
  Each word's run is kept, and a phrase or a proximity holds words of one run
  alone, so the keep- options bound them as they bound a cursor's hit.
- **A word's place**, kept in the document's word table by position: its page
  (the page its first character is on), its run, and its quads, one for each
  line it lies on, each the box `TextLine::span_quad` gives its characters on
  that line — the box a page's search gives the same characters.

A document no password has opened, or one whose handler this build does not
implement, is not added: `add` answers `IndexError::Unreadable(reason)`, with
FT-21's `UnsearchedReason`, and the index is unchanged (ruling 10). So is one
of more than **`MAX_DOCUMENT_WORDS`, 2^22** words — about ten thousand pages
of dense prose, whose word table and postings take a few hundred megabytes —
`IndexError::TooManyWords`, rather than an index of its first part, which
would answer every later word as absent. `bounds_ledger.rs` holds the cap.

### The dictionary and the postings

The dictionary is a **trie** over the terms' Unicode scalar values: each node
a prefix, its children kept in a vector sorted by scalar value, each node that
ends a term holding that term's postings. Inserting a term costs its length in
nodes, however many terms the dictionary already holds, so the build is linear
in what it reads; the trie's nodes in order are the sorted dictionary, and a
node is exactly a prefix the fuzzy walk enters or passes over.

A **posting** is `(DocumentId, position)`. Documents are added one at a time
and read in order, so each term's postings are appended in increasing order and
are never sorted again; nothing in the dictionary is re-sorted when a document
is added. The build counts, in MS-01's `Work` tally, each word read
(`index_words`), each posting written (`index_postings`) and each trie node
entered (`index_term_steps`): at most `2W + C` for a document of `W` words of
`C` scalar values, beside what its text extraction already counts.

### Queries

A query is a typed value:

```rust
#[non_exhaustive]
pub enum Query {
    Term(String),
    Phrase(Vec<String>),
    Fuzzy { term: String, distance: u8 },
    And(Vec<Query>),
    Or(Vec<Query>),
    Not { include: Box<Query>, exclude: Box<Query> },
    Near { left: Box<Query>, right: Box<Query>, within: u32 },
}
```

Each string is folded as the index folded its terms and must be one word: a
string that folds to no word or to more than one is
`QueryError::NotOneWord`, so a caller who means a phrase says `Phrase`. A
`Fuzzy` distance past **`MAX_EDIT_DISTANCE`, 2**, and a `Near` past
**`MAX_PROXIMITY`, 1 000** words, are `QueryError::OverCap`; an empty `And`,
`Or` or `Phrase` is `QueryError::Empty`.

`TextIndex::query(&Query) -> Result<Vec<IndexHit>, QueryError>`. A **match**
is a set of word positions on one page of one document, the page its first
word's; each operator makes its matches from its operands' as sorted lists
merged in one pass:

- **`Term`**: one match for each posting of the term.
- **`Phrase`**: one match for each position `p` at which the first word's term
  stands and the `i`-th word's term stands at `p + i`, all in one run.
- **`Fuzzy`**: the matches of every term within the distance (below), merged.
- **`And`**: on each page where every operand has a match, one match holding
  every operand's words on that page. The boolean operators combine on the
  page because a hit names a page and boxes words on it; a caller after
  documents groups the hits by document.
- **`Or`**: every operand's matches, merged.
- **`Not`**: the matches of `include` on pages where `exclude` has none — a
  difference, never a complement, which has no bound.
- **`Near`**: for each match of `left`, the nearest match of `right` in its
  run whose words are within `within` positions of its own, either side, the
  earlier on a tie; one match holding both. A `left` match with none is no
  match. The distance is the fewest positions between a word of one and a
  word of the other; a match of `right` sharing a word with the match of
  `left` is not beside it, and a match of `left` whose words are in two runs
  has no run to look in.

**Hits** are the matches in document, page and first-position order, a total
order with no tie: two matches of one first position are ordered by their
word sets compared as sorted lists. `IndexHit { document: DocumentId, page:
u32, words: Vec<HitWord> }`, each `HitWord { position, page, text, quads }`
read from the word table, `text` the word as the page states it — so a hit's
boxes are its words' boxes, a word mended across a page boxed on both.

### Error-tolerant terms

The distance is **Levenshtein distance over Unicode scalar values**: the
fewest insertions, deletions and substitutions of one scalar value that turn
one folded term into the other; a transposition costs two. Scalar values, not
bytes, so a substitution of `é` costs one in UTF-8 as in any other form; not
grapheme clusters, because the fold has already removed what a reader would
call a mark where diacritics are insignificant, and a cluster rule would add
UAX #29's other segmentation to every comparison.

The walk is the Levenshtein automaton for the query term `q` of `m` values
and distance `d`, simulated as its rows: each trie node entered carries the
row of `m + 1` distances from its prefix to each prefix of `q`, computed from
its parent's row in `m` steps; a node whose row's least value is above `d` is
not entered further, since no extension of its prefix comes within `d` of `q`;
a node that ends a term whose row's last value is at most `d` contributes that
term. So the walk enters exactly the prefixes within `d` of some prefix of
`q`, and the terms it finds are exactly those within `d`. Each prefix entered
is counted (`fuzzy_prefixes`), the bound FT-22.4's guard holds: no more than
the dictionary prefixes a brute force in the test finds within `d` of a prefix
of `q`.

*Why 2.* At distance 1 a term reaches its typing slips; at 2 a dropped and a
doubled letter together; past that a word of five letters reaches most words
of its length, and the prefixes the walk enters grow with the dictionary's
breadth to the power of the distance. A term of `d` values or fewer matches
every term of up to `2d`, which is what the distance means; a caller chooses
it.

### Determinism and memory

Nothing is hashed: the trie is ordered, the postings are appended in order,
every merge reads sorted lists, and a hit's order is total. The index is plain
vectors in memory: a word costs its posting, its word-table entry and its
quads, about a hundred bytes. `TextIndex` is `Send` and `Sync`, so one built
index answers queries from several threads; building is one thread's.

## Milestones

1. **FT-22.2, the build.** Exit: `text_index.rs` (new)
   `every_word_is_posted_at_its_position` (built documents, positions worked
   out from `TextLine::words` and the joins), `folding_follows_the_options_the_index_was_built_with`,
   and the counted guard `building_the_index_is_counted_linear`: the work over
   4n generated one-page documents, each bringing words of its own, stays
   within A2's ratio, 4.4, of the work over n, in the default and
   `bundled-fonts` builds and in MS-01's guard suite on the four targets; an
   unreadable document and one past `MAX_DOCUMENT_WORDS` are refused with the
   index unchanged, `bounds_ledger.rs` holding the cap.
2. **FT-22.3, the typed queries.** Exit: `text_index.rs`
   `boolean_queries_are_the_set_algebra_of_their_terms`,
   `a_phrase_needs_consecutive_positions` (one across a page break, found, and
   one across a `keep_paragraphs` boundary, not found) and
   `proximity_counts_words_in_either_order`, each against the answer a
   brute-force scan of the extracted words gives in the test over built sets of
   several documents, and `a_hit_s_boxes_are_its_words_boxes` against
   `TextLine::words`; both builds; `bounds_ledger.rs` holds `MAX_PROXIMITY` to
   its row.
3. **FT-22.4, error-tolerant terms.** Exit: `text_index.rs`
   `a_fuzzy_term_finds_exactly_the_terms_within_its_distance` (every dictionary
   term checked by a dynamic-programming edit distance written in the test),
   `fuzzy_terms_compose_with_the_boolean_operators`, and the counted guard
   `the_fuzzy_walk_enters_only_prefixes_it_can_accept` in MS-01's guard suite;
   `bounds_ledger.rs` holds `MAX_EDIT_DISTANCE` to its row.
4. **FT-22.5, the suite and the fingerprint.** Exit: `text_index.rs`
   `the_committed_fixtures_answer_the_query_table` over `testdata/` (the
   encrypted fixtures with their `testdata/README.md` passwords) and the
   committed books in `crates/tinker-pdf/tests/epub/`, each row's hits computed
   in the test by brute force over the same extracted text and non-empty where
   the table says one exists; `determinism.rs`
   `text_index_answers_are_stable_across_targets`, its documents built in the
   test or included by `include_bytes!`, entered in the roster, on Linux,
   Windows and `wasm32-wasip1`.
5. **FT-22.6, the speed rows.** `build a text index of 100 third-size pages`
   and `answer a query table from a text index` in MS-04's text group: an
   index built over 100 generated pages, and a table of ten queries, one or
   more for each operator, answered from it. Exit: `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds both in the bench file
   and `baseline.json`.

## Risks

| Risk | Mitigation |
| --- | --- |
| The index and the document search read different text | One reader of the joined text serves both, with the same options; FT-22.3's phrase across a page break is the cursor's |
| A fuzzy query of a short term at distance 2 reaches most of the dictionary | The walk is bounded by the prefixes within the distance, counted and guarded; the cap is 2 and the caller chooses |
| The build turns superlinear as the dictionary grows | A trie insert costs the term's length, postings are appended in order, and the counted guard holds 4n documents to 4.4 times n |
| A document too large for memory | `MAX_DOCUMENT_WORDS` refuses it by name, with the index unchanged |
| A boolean answer at the page surprises a caller who wanted documents | The scope is stated, and hits carry their document, so grouping them is one pass |
