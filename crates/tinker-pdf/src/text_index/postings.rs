//! The text index's dictionary and word tables (`docs/design/text-index.md`,
//! "The dictionary and the postings").
//!
//! The dictionary is a trie over the terms' Unicode scalar values: a node a
//! prefix, its children in a vector sorted by scalar value, and each node that
//! ends a term holding that term's postings. Inserting a term costs its length
//! in nodes however many terms the trie already holds, and the trie's nodes in
//! order are the sorted dictionary.
//!
//! A document's words are read whole before anything is added
//! ([`Reading`]): its word table, and each word's term. Adding it sorts its
//! words by term once and walks the trie once for each distinct term,
//! appending that term's positions. Documents are added in order and their
//! positions are sorted, so every term's postings are appended in increasing
//! order and nothing in the dictionary is ever sorted again. A document that
//! is refused is dropped as it was read, and the dictionary never saw it.

use tinker_pdf_content::Quad;

use crate::document_search::WalkedWord;

/// A posting as the dictionary keeps it: a document's id and a word's
/// position in it. The word's page is its word table's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Entry {
    pub(super) document: u32,
    pub(super) position: u32,
}

/// The sorted term dictionary, a trie whose root is node 0.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Dictionary {
    nodes: Vec<Node>,
}

/// One prefix of the dictionary's terms.
#[derive(Clone, Debug, Default, PartialEq)]
struct Node {
    /// The prefixes one scalar value longer, by that value, sorted.
    children: Vec<(char, usize)>,
    /// Where the term this prefix spells stands, in document and position
    /// order; empty for a prefix that is no term.
    postings: Vec<Entry>,
}

impl Default for Dictionary {
    fn default() -> Dictionary {
        Dictionary {
            nodes: vec![Node::default()],
        }
    }
}

impl Dictionary {
    /// The node that ends `term`, made with every prefix on its way that is
    /// not there yet; each node entered, the ones made among them, is counted
    /// into `steps`.
    fn enter(&mut self, term: &str, steps: &mut u64) -> usize {
        let mut at = 0usize;
        for c in term.chars() {
            *steps += 1;
            let Some(node) = self.nodes.get(at) else {
                return at;
            };
            at = match node.children.binary_search_by_key(&c, |&(value, _)| value) {
                Ok(found) => node.children.get(found).map_or(at, |&(_, child)| child),
                Err(slot) => {
                    let child = self.nodes.len();
                    self.nodes.push(Node::default());
                    if let Some(node) = self.nodes.get_mut(at) {
                        node.children.insert(slot, (c, child));
                    }
                    child
                }
            };
        }
        at
    }

    /// The node that ends `term`, if the dictionary holds the prefix.
    fn find(&self, term: &str) -> Option<&Node> {
        let mut at = self.nodes.first()?;
        for c in term.chars() {
            let found = at
                .children
                .binary_search_by_key(&c, |&(value, _)| value)
                .ok()?;
            let &(_, child) = at.children.get(found)?;
            at = self.nodes.get(child)?;
        }
        Some(at)
    }

    /// The postings of exactly `term`, in document and position order; none
    /// where it is no term of the dictionary.
    pub(super) fn postings(&self, term: &str) -> &[Entry] {
        self.find(term).map_or(&[], |node| node.postings.as_slice())
    }

    /// The root, the empty prefix, which a walk of the trie starts from.
    pub(super) const ROOT: usize = 0;

    /// The prefixes one scalar value longer than node `at`'s, by that value,
    /// sorted.
    pub(super) fn children(&self, at: usize) -> &[(char, usize)] {
        self.nodes
            .get(at)
            .map_or(&[], |node| node.children.as_slice())
    }

    /// The postings of the term node `at` spells; none where it spells no
    /// term.
    pub(super) fn postings_at(&self, at: usize) -> &[Entry] {
        self.nodes
            .get(at)
            .map_or(&[], |node| node.postings.as_slice())
    }

    /// Every term, in the dictionary's order — by scalar value, which is
    /// `str`'s — each with its postings.
    pub(super) fn terms(&self) -> Vec<(String, &[Entry])> {
        let mut out = Vec::new();
        // Each node with the prefix it spells, its children pushed last
        // first so that they are read in order. An explicit stack: a term may
        // be as long as a page's text.
        let mut stack: Vec<(usize, String)> = vec![(0, String::new())];
        while let Some((at, prefix)) = stack.pop() {
            let Some(node) = self.nodes.get(at) else {
                continue;
            };
            for &(c, child) in node.children.iter().rev() {
                let mut longer = prefix.clone();
                longer.push(c);
                stack.push((child, longer));
            }
            if !node.postings.is_empty() {
                out.push((prefix, node.postings.as_slice()));
            }
        }
        out
    }
}

/// One document's words by position: the page each stands on, its run, its
/// quads and its text as the page states it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct WordTable {
    /// Each word, by position.
    places: Vec<Place>,
    /// Every word's quads, each with its page, in position order.
    quads: Vec<(u32, Quad)>,
    /// Every word's text, in position order.
    text: String,
}

/// Where one word stands, and where its quads and its text end in its
/// table's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    page: u32,
    run: u32,
    quads_end: usize,
    text_end: usize,
}

/// One word read out of a [`WordTable`].
pub(super) struct Placed<'a> {
    pub(super) page: u32,
    pub(super) run: u32,
    pub(super) quads: &'a [(u32, Quad)],
    pub(super) text: &'a str,
}

impl WordTable {
    /// How many words the document has.
    pub(super) fn len(&self) -> usize {
        self.places.len()
    }

    /// The word at `position`.
    pub(super) fn get(&self, position: usize) -> Option<Placed<'_>> {
        let place = self.places.get(position)?;
        let (quads_start, text_start) = position
            .checked_sub(1)
            .and_then(|before| self.places.get(before))
            .map_or((0, 0), |before| (before.quads_end, before.text_end));
        Some(Placed {
            page: place.page,
            run: place.run,
            quads: self.quads.get(quads_start..place.quads_end)?,
            text: self.text.get(text_start..place.text_end)?,
        })
    }

    /// The page of the word at `position`.
    pub(super) fn page(&self, position: usize) -> Option<u32> {
        self.places.get(position).map(|place| place.page)
    }
}

/// A document's words as they are read, before it is added: its word table,
/// and each word's term.
#[derive(Default)]
pub(super) struct Reading {
    table: WordTable,
    /// Every word's term, in position order.
    terms: String,
    /// Where each word's term ends in `terms`.
    term_ends: Vec<usize>,
}

impl Reading {
    /// How many words have been read.
    pub(super) fn len(&self) -> usize {
        self.table.places.len()
    }

    /// `word`, read at the next position.
    pub(super) fn push(&mut self, word: &WalkedWord<'_>) {
        self.terms.push_str(word.term);
        self.term_ends.push(self.terms.len());
        self.table.quads.extend_from_slice(word.quads);
        self.table.text.push_str(word.text);
        self.table.places.push(Place {
            page: word.page,
            run: word.run,
            quads_end: self.table.quads.len(),
            text_end: self.table.text.len(),
        });
    }

    /// The term of the word at `position`.
    fn term(&self, position: usize) -> &str {
        let start = position
            .checked_sub(1)
            .and_then(|before| self.term_ends.get(before))
            .copied()
            .unwrap_or(0);
        let end = self.term_ends.get(position).copied().unwrap_or(start);
        self.terms.get(start..end).unwrap_or("")
    }

    /// The document added to `dictionary` as document `document`: its words
    /// sorted by term once, then for each distinct term one walk of the trie
    /// and its positions appended in order. Returns its word table, and the
    /// postings written and the nodes entered, for the tally.
    pub(super) fn add(self, document: u32, dictionary: &mut Dictionary) -> (WordTable, u64, u64) {
        // Every position is below `MAX_DOCUMENT_WORDS`, so it is a `u32`.
        let mut order: Vec<u32> = (0..self.len())
            .filter_map(|position| u32::try_from(position).ok())
            .collect();
        order.sort_by(|&one, &other| {
            self.term(one as usize)
                .cmp(self.term(other as usize))
                .then(one.cmp(&other))
        });
        let (mut postings, mut steps) = (0u64, 0u64);
        let mut at = 0usize;
        while let Some(&first) = order.get(at) {
            let term = self.term(first as usize);
            let node = dictionary.enter(term, &mut steps);
            while let Some(&position) = order.get(at) {
                if self.term(position as usize) != term {
                    break;
                }
                if let Some(node) = dictionary.nodes.get_mut(node) {
                    node.postings.push(Entry { document, position });
                    postings += 1;
                }
                at += 1;
            }
        }
        (self.table, postings, steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `term` read on `page`, stating it upper-cased.
    fn push(reading: &mut Reading, term: &str, page: u32) {
        reading.push(&WalkedWord {
            term,
            page,
            run: 0,
            quads: &[],
            text: &term.to_uppercase(),
        });
    }

    /// A trie lists its terms in `str` order, each with its postings in
    /// document and position order, and a term walks its length in nodes.
    #[test]
    fn the_dictionary_is_sorted_and_its_postings_appended_in_order() {
        let mut dictionary = Dictionary::default();
        let mut first = Reading::default();
        for term in ["cab", "ab", "a", "cab", "\u{e9}t\u{e9}", "abc"] {
            push(&mut first, term, 0);
        }
        let (table, postings, steps) = first.add(0, &mut dictionary);
        assert_eq!(table.len(), 6);
        assert_eq!(postings, 6);
        // Distinct terms: a, ab, abc, cab, été — each walked its length once.
        assert_eq!(steps, 1 + 2 + 3 + 3 + 3);
        let mut second = Reading::default();
        for term in ["ab", "b", "cab"] {
            push(&mut second, term, 4);
        }
        let (_, postings, steps) = second.add(1, &mut dictionary);
        assert_eq!((postings, steps), (3, 2 + 1 + 3));

        let terms: Vec<String> = dictionary
            .terms()
            .into_iter()
            .map(|(term, _)| term)
            .collect();
        let mut sorted = terms.clone();
        sorted.sort();
        assert_eq!(terms, sorted);
        assert_eq!(terms, ["a", "ab", "abc", "b", "cab", "\u{e9}t\u{e9}"]);
        let entry = |document, position| Entry { document, position };
        assert_eq!(
            dictionary.postings("cab"),
            [entry(0, 0), entry(0, 3), entry(1, 2)]
        );
        assert_eq!(dictionary.postings("ab"), [entry(0, 1), entry(1, 0)]);
        assert!(dictionary.postings("ca").is_empty(), "a prefix is no term");
        assert!(dictionary.postings("zebra").is_empty());
    }

    /// A word table hands each word back with its own quads and text.
    #[test]
    fn a_word_table_holds_each_words_place() {
        let quad = |x: f64| Quad {
            ul: (x, 10.0),
            ur: (x + 1.0, 10.0),
            ll: (x, 0.0),
            lr: (x + 1.0, 0.0),
        };
        let mut reading = Reading::default();
        reading.push(&WalkedWord {
            term: "one",
            page: 2,
            run: 1,
            quads: &[(2, quad(0.0))],
            text: "One",
        });
        reading.push(&WalkedWord {
            term: "twothree",
            page: 2,
            run: 1,
            quads: &[(2, quad(5.0)), (3, quad(0.0))],
            text: "twothree",
        });
        let (table, _, _) = reading.add(0, &mut Dictionary::default());
        let second = table.get(1).expect("the second word");
        assert_eq!((second.page, second.run, second.text), (2, 1, "twothree"));
        assert_eq!(second.quads, [(2, quad(5.0)), (3, quad(0.0))]);
        let first = table.get(0).expect("the first word");
        assert_eq!((first.text, first.quads.len()), ("One", 1));
        assert!(table.get(2).is_none());
        assert_eq!(table.page(1), Some(2));
    }
}
