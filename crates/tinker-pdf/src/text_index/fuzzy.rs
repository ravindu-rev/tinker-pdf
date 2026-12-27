//! Error-tolerant terms (`docs/design/text-index.md`, "Error-tolerant
//! terms"): a [`crate::Query::Fuzzy`] term and a distance, answered by every
//! term of the dictionary within that distance of it, found by walking the
//! trie with the term's Levenshtein automaton.
//!
//! The distance is Levenshtein's over Unicode scalar values: the fewest
//! insertions, deletions and substitutions of one scalar value that turn one
//! folded term into the other, a transposition costing two.
//!
//! The automaton is simulated as its rows. Each trie node the walk enters
//! carries the row of `m + 1` distances from its prefix to each prefix of the
//! query term `q` of `m` values, computed from its parent's row in `m` steps.
//! A row whose least value is past the distance is the automaton's dead
//! state: no extension of its prefix comes within the distance of `q`, so the
//! node is not entered and nothing under it is read. A node that ends a term,
//! whose row's last value is within the distance, contributes that term's
//! postings. The least value of a row never falls as its prefix grows, so the
//! prefixes within the distance of a prefix of `q` are closed under taking a
//! prefix: the walk enters exactly those, and finds exactly the terms within
//! the distance. Each prefix entered, the root's empty one among them, is
//! counted (`Stats::fuzzy_prefixes`), the figure FT-22.4's guard holds to the
//! prefixes a brute force finds within the distance of a prefix of `q`.

use super::postings::{Dictionary, Entry};

/// The most edits a [`crate::Query::Fuzzy`] term may stand from the terms it
/// finds: 2. A term past it is refused ([`crate::QueryError::OverCap`]) rather
/// than answered.
///
/// A bound on work: the prefixes the walk enters grow with the dictionary's
/// breadth to the power of the distance. At 1 a term reaches its typing
/// slips, and at 2 a dropped and a doubled letter together; past that a word
/// of five letters reaches most words of its length. A term of `d` values or
/// fewer finds every term of up to `2d`, which is what the distance means.
///
/// | | Edits |
/// | --- | --- |
/// | The most any fixture in this repository asks: the firing test's, at the cap and one past it, and `tests/text_index.rs`'s fuzzy queries | 2 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **2** |
///
/// The three zeros are facts about what those paths do: none of them builds
/// or asks an index, which only a caller does.
///
/// Two letters that changed places are two edits, and no more of them are
/// looked for:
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
/// use tinker_pdf::{IndexOptions, Query, QueryError, TextIndex, MAX_EDIT_DISTANCE};
///
/// let mut index = TextIndex::new(&IndexOptions::default());
/// index.add(&rates)?;
/// let slip = |distance: u8| index.query(&Query::Fuzzy { term: "charegd".to_owned(), distance });
/// assert_eq!(slip(MAX_EDIT_DISTANCE)?.len(), 1);
/// assert!(matches!(slip(MAX_EDIT_DISTANCE + 1), Err(QueryError::OverCap { .. })));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_EDIT_DISTANCE: u8 = 2;

/// The postings of every term of `dictionary` within `distance` edits of
/// `term`, in document and position order, by the walk the module
/// documentation states; each prefix the walk entered counted into
/// `entered`.
pub(super) fn postings(
    dictionary: &Dictionary,
    term: &str,
    distance: u8,
    entered: &mut u64,
) -> Vec<Entry> {
    let query: Vec<char> = term.chars().collect();
    let limit = u32::from(distance);
    // The empty prefix's row: `j` edits from each prefix `q[..j]`.
    let root: Vec<u32> = (0..=query.len())
        .map(|j| u32::try_from(j).unwrap_or(u32::MAX))
        .collect();
    let mut out: Vec<Entry> = Vec::new();
    // The nodes entered and not yet read, each with its row; its least value
    // is 0, so the root is entered. An explicit stack: a term may be as long
    // as a page's text, and the walk as deep as the term and the distance.
    *entered += 1;
    let mut stack = vec![(Dictionary::ROOT, root)];
    while let Some((at, row)) = stack.pop() {
        if row.last().is_some_and(|&last| last <= limit) {
            out.extend_from_slice(dictionary.postings_at(at));
        }
        for &(value, child) in dictionary.children(at) {
            let next = step(&row, &query, value);
            if next.iter().min().is_some_and(|&least| least <= limit) {
                *entered += 1;
                stack.push((child, next));
            }
        }
    }
    // Every posting is one term's, and each term's are in order: one sort
    // merges them.
    out.sort_unstable();
    out
}

/// The row of the prefix one value, `value`, longer than the prefix whose row
/// is `row`: for each `j`, the fewest edits from it to `query[..j]`.
fn step(row: &[u32], query: &[char], value: char) -> Vec<u32> {
    let mut next = Vec::with_capacity(row.len());
    next.push(row.first().copied().unwrap_or(0).saturating_add(1));
    for (j, &wanted) in query.iter().enumerate() {
        let substituted = row
            .get(j)
            .copied()
            .unwrap_or(u32::MAX)
            .saturating_add(u32::from(wanted != value));
        let deleted = row
            .get(j + 1)
            .copied()
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let inserted = next.last().copied().unwrap_or(u32::MAX).saturating_add(1);
        next.push(substituted.min(deleted).min(inserted));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row of `prefix` against `query`, stepped from the empty prefix's.
    fn row(prefix: &str, query: &str) -> Vec<u32> {
        let query: Vec<char> = query.chars().collect();
        let mut row: Vec<u32> = (0..=query.len() as u32).collect();
        for value in prefix.chars() {
            row = step(&row, &query, value);
        }
        row
    }

    /// A row's last value is the Levenshtein distance between its prefix and
    /// the whole query, over scalar values, a transposition costing two.
    #[test]
    fn a_rows_last_value_is_the_edit_distance() {
        let distance = |a: &str, b: &str| row(a, b).last().copied();
        assert_eq!(distance("kitten", "sitting"), Some(3));
        assert_eq!(distance("colour", "color"), Some(1));
        assert_eq!(distance("form", "from"), Some(2), "a transposition is two");
        assert_eq!(distance("", "abc"), Some(3));
        assert_eq!(distance("abc", ""), Some(3));
        assert_eq!(distance("r\u{e9}sum\u{e9}", "resume"), Some(2));
        assert_eq!(
            distance("\u{4e2d}\u{6587}", "\u{4e2d}"),
            Some(1),
            "one scalar value, whatever its bytes"
        );
        // Each value is the distance to that prefix of the query.
        assert_eq!(row("co", "colour"), [2, 1, 0, 1, 2, 3, 4]);
    }
}
