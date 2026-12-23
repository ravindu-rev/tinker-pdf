//! Which of the blocks that stand alone in a margin are the text's.
//!
//! A document of a page or two does not say whether a line in a margin runs
//! ([`crate::InferenceWarning::NoCrossPageEvidence`]), and what a page's end
//! leaves alone there of a paragraph, its first line or its last, is such a
//! line. A sentence can say it: one that is open at the foot of a page, or of
//! a column, goes on at the head of the next, and the two blocks it is in are
//! the text's.
//!
//! **Where it is open**: in the last block of the text there; and where that
//! ends a sentence, in the block below it that ends none, if there is one such
//! and its last line is as long as a paragraph's that goes on
//! ([`FULL_LINE`]). A running foot is neither.
//!
//! **Where it goes on**: in a block down to the first of the text there, the
//! first of these that is one alone: one in the margin that may go on with a
//! sentence and ends one; the text's, where that may; one in the margin that
//! begins with a small letter, or that ends a sentence, as what follows an open
//! text does and a running head does not.

/// How long the last line of a block is that goes on over the page, as a share
/// of the longest line of the page's text: the word after it had no room.
pub(super) const FULL_LINE: f64 = 0.75;

/// A block of a document's text, or one that no order was found for.
#[derive(Clone, Debug)]
pub(super) struct Block {
    /// Its number in the document.
    pub(super) number: u32,
    /// Whether it is the text's.
    pub(super) is_text: bool,
    /// Whether it is at the head of a page or of a column that the block
    /// before it is not on.
    pub(super) starts: bool,
    pub(super) begins: Begins,
    /// Whether a sentence ends with it.
    pub(super) ended: bool,
    /// Whether its last line is as long as [`FULL_LINE`] says.
    pub(super) full: bool,
}

/// What a block begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Begins {
    /// A small letter.
    Small,
    /// A letter of a script that has no capitals.
    Letter,
    /// Anything else: a sentence that goes on may do so, but no more than one
    /// that begins.
    Other,
}

impl Begins {
    pub(super) fn of(text: &str) -> Begins {
        match text.chars().next() {
            Some(c) if c.is_lowercase() => Begins::Small,
            Some(c) if c.is_alphabetic() && !c.is_uppercase() => Begins::Letter,
            _ => Begins::Other,
        }
    }
}

/// Has the blocks of `blocks`, in the order they are read, that a sentence
/// says are the text's be that.
pub(super) fn place(blocks: &mut [Block]) {
    let mut starts: Vec<usize> = (0..blocks.len())
        .filter(|at| *at == 0 || blocks.get(*at).is_some_and(|block| block.starts))
        .collect();
    starts.push(blocks.len());
    for around in starts.windows(3) {
        let &[from, at, to] = around else {
            continue;
        };
        if let Some((open, goes_on)) = sentence(blocks, from..at, at..to) {
            for at in [open, goes_on] {
                if let Some(block) = blocks.get_mut(at) {
                    block.is_text = true;
                }
            }
        }
    }
}

/// The two blocks that hold one sentence, which is open in the one at the end
/// of the blocks `before` and goes on in the other at the start of `after`.
fn sentence(
    blocks: &[Block],
    before: std::ops::Range<usize>,
    after: std::ops::Range<usize>,
) -> Option<(usize, usize)> {
    let block = |at: usize| blocks.get(at);
    let is_text = |at: &usize| block(*at).is_some_and(|block| block.is_text);
    // The one of the blocks in the margin at `among` that `is_it` holds of,
    // where there is one.
    let one = |among: std::ops::Range<usize>, is_it: &dyn Fn(&Block) -> bool| {
        let mut found = among.filter(|at| !is_text(at) && block(*at).is_some_and(is_it));
        found.next().filter(|_| found.next().is_none())
    };
    let last = before.clone().rev().find(is_text);
    let open = match last.filter(|at| block(*at).is_some_and(|block| !block.ended)) {
        Some(text) => text,
        None => {
            let below = last.map_or(before.start, |last| last + 1)..before.end;
            one(below, &|block| !block.ended && block.full)?
        }
    };

    let next = after.clone().find(is_text);
    let above = after.start..next.unwrap_or(after.end);
    let may = |block: &Block| block.begins != Begins::Other;
    let goes_on = one(above.clone(), &|block| may(block) && block.ended)
        .or_else(|| next.filter(|at| block(*at).is_some_and(may)))
        .or_else(|| {
            one(above, &|block| {
                block.begins == Begins::Small || (block.ended && is_text(&open))
            })
        });
    Some((open, goes_on?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [usize; 0] = [];

    /// Blocks as they are read, a page after each `|`: `T` for one of the text
    /// and `m` for one in a margin, then what it begins with, `s` for a small
    /// letter, `l` for a letter of a script without capitals and `C` for
    /// anything else, then `.` for one that ends a sentence, `-` for one that
    /// ends none, and `=` for one that ends none with a full line. The answer
    /// is the blocks in a margin that are the text's, by their place.
    fn placed(pages: &str) -> Vec<usize> {
        let mut blocks = Vec::new();
        for page in pages.split('|') {
            for (at, block) in page.split_whitespace().enumerate() {
                let [kind, begins, ends] = block.as_bytes() else {
                    panic!("{block}");
                };
                blocks.push(Block {
                    number: 0,
                    is_text: *kind == b'T',
                    starts: at == 0,
                    begins: match begins {
                        b's' => Begins::Small,
                        b'l' => Begins::Letter,
                        _ => Begins::Other,
                    },
                    ended: *ends == b'.',
                    full: *ends == b'=',
                });
            }
        }
        let text: Vec<bool> = blocks.iter().map(|block| block.is_text).collect();
        place(&mut blocks);
        let now = blocks.iter().zip(text).enumerate();
        now.filter(|(_, (block, was))| block.is_text && !was)
            .map(|(at, _)| at)
            .collect()
    }

    /// The last lines of a paragraph, alone at the head of a page, whatever
    /// stands over them; and a head or a foot that is no part of the sentence.
    #[test]
    fn a_sentence_goes_on_at_the_head_of_a_page() {
        assert_eq!(placed("TC- | ms. TC."), [1]);
        assert_eq!(placed("TC- mC- | mC- ms. TC."), [3]);
        // With no mark at its end, or with a name at its start.
        assert_eq!(placed("TC- | ms- TC."), [1]);
        assert_eq!(placed("TC- | mC. TC."), [1]);
        assert_eq!(placed("Tl- | ml- ml. Tl."), [2]);
        assert_eq!(placed("TC- | mC. "), [1]);
        // The text's own block goes on, under a head in small letters or one
        // that ends in a mark.
        assert_eq!(placed("TC- | ms- Ts."), NONE);
        assert_eq!(placed("TC- | mC. Ts."), NONE);
        assert_eq!(placed("Tl- | ml- Tl."), NONE);
        // Nothing is open, or nothing says which goes on.
        assert_eq!(placed("TC. | ms. TC."), NONE);
        assert_eq!(placed("TC- | mC- TC."), NONE);
        assert_eq!(placed("TC- | ml- TC."), NONE);
        assert_eq!(placed("TC- | mC. mC. TC."), NONE);
    }

    /// The first lines of one, alone at the foot of a page.
    #[test]
    fn a_sentence_is_open_at_the_foot_of_a_page() {
        assert_eq!(placed("TC. mC= | Ts."), [1]);
        assert_eq!(placed("TC. mC= mC- | mC- Ts."), [1]);
        assert_eq!(placed("mC= | Tl."), [0]);
        // Both its parts stand in a margin.
        assert_eq!(placed("TC. mC= | mC- ms. TC."), [1, 3]);
        assert_eq!(placed("TC. mC= | ms- TC."), [1, 2]);
        // A foot: a short line, or one under a text that is open itself.
        assert_eq!(placed("TC. mC- | Ts."), NONE);
        assert_eq!(placed("TC- mC= | Ts."), NONE);
        // One that nothing goes on from.
        assert_eq!(placed("TC. mC= | TC."), NONE);
        assert_eq!(placed("TC. mC= | mC. TC."), NONE);
        assert_eq!(placed("TC. mC="), NONE);
    }

    /// Each page's end is looked at with what the one before it said.
    #[test]
    fn a_block_placed_is_the_next_pages_text() {
        assert_eq!(placed("TC- | ms= | ms. TC."), [1, 2]);
        assert_eq!(placed("TC. mC= | ms= | Ts."), [1, 2]);
        assert_eq!(placed(""), NONE);
    }

    #[test]
    fn what_a_text_begins_with() {
        let begins = ["e", "E", "\u{5D0}", "\u{4E00}", "3", "(", ""].map(Begins::of);
        use Begins::{Letter, Other, Small};
        assert_eq!(begins, [Small, Other, Letter, Letter, Other, Other, Other]);
    }
}
