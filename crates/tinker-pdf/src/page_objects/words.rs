//! What an edit changes of a text: the text as it was and as it is to be, compared
//! word by word, and which character of the one says how each new one of the other
//! is set (`docs/design/text-editing.md`, "What an edit changes").

use std::collections::HashMap;
use std::ops::Range;

use tinker_pdf_unicode::grapheme;
use tinker_pdf_unicode::uax14::{opportunities, Tailoring};
use tinker_pdf_unicode::unicode::{line_break_class, Class};

/// A word of a text made out of another, or white space between two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Word {
    /// Its bytes.
    pub(super) of: Range<usize>,
    pub(super) was: Was,
}

/// What a word was in the text another was made out of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Was {
    /// The same word, which begins at this byte there.
    Same(usize),
    /// Another or none. Each of its characters is set as the one at this byte there.
    Other(Vec<usize>),
}

/// `text` as the one paragraph it is, whatever lines are ended in it: each of what
/// parts two paragraphs (UAX #9, class B) as white space of as many bytes.
pub(super) fn as_one(text: &str) -> String {
    let space = |c| match c {
        '\n' | '\r' | '\u{1C}'..='\u{1E}' => ' ',
        '\u{85}' => '\u{A0}',
        '\u{2029}' => '\u{2003}',
        c => c,
    };
    text.chars().map(space).collect()
}

/// Whether a line may end in `c`, which is then no part of it to be seen.
pub(super) fn is_space(c: char) -> bool {
    c.is_whitespace() && line_break_class(c) != Class::GL
}

/// Whether a line ends at `c` whatever room it has (UAX #14, LB4 and LB5): at a line
/// feed, a carriage return and their like.
pub(super) fn is_end(c: char) -> bool {
    let ends = [Class::BK, Class::CR, Class::LF, Class::NL];
    ends.contains(&line_break_class(c))
}

/// The words of `text`, what stands between two places a line may end (UAX #14) that
/// part no character from its marks, white space apart from them and what ends a line by
/// itself.
pub(super) fn words(text: &str) -> Vec<Range<usize>> {
    let units = grapheme::units(text);
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    for end in opportunities(text, Tailoring::UAX14) {
        if units.binary_search(&end.at).is_err() {
            continue;
        }
        let said = text.get(from..end.at).unwrap_or_default();
        let word = said.trim_end_matches(is_space);
        let mut at = from + word.len();
        if at > from {
            out.push(from..at);
        }
        // What the last one of them goes on with.
        let mut last = None;
        for c in said[word.len()..].chars() {
            let next = at + c.len_utf8();
            let goes_on = last.is_some_and(|last| match (is_end(last), is_end(c)) {
                (true, _) => (last, c) == ('\r', '\n'),
                (false, ends) => !ends,
            });
            match out.last_mut().filter(|_| goes_on) {
                Some(space) => space.end = next,
                None => out.push(at..next),
            }
            last = Some(c);
            at = next;
        }
        from = end.at;
    }
    out
}

/// `new`, made out of `old`, as words. Of `old` a word may be drawn as one with the
/// next, which `goes_on` says of the byte where that begins: the two are the same
/// together or not at all.
pub(super) fn compared(old: &str, new: &str, goes_on: impl Fn(usize) -> bool) -> Vec<Word> {
    let (was, is) = (words(old), words(new));
    let mut known: HashMap<&str, usize> = HashMap::new();
    let was_said = was.iter().filter_map(|word| old.get(word.clone()));
    let is_said = is.iter().filter_map(|word| new.get(word.clone()));
    let mut numbers: Vec<usize> = Vec::with_capacity(was.len() + is.len());
    for word in was_said.chain(is_said) {
        let next = known.len();
        numbers.push(*known.entry(word).or_insert(next));
    }
    let (numbers, others) = numbers.split_at(was.len());
    let mut likeness = Likeness {
        old: (old, &was),
        new: (new, &is),
        left: LOOKED_AT,
    };
    let stands = matched(numbers, others, &mut likeness);

    // What is the same; and what is drawn as one goes on as one.
    let same = stands.iter().zip(numbers);
    let same = same.map(|(other, number)| {
        let own = (*other)?;
        (others.get(own) == Some(number)).then_some(own)
    });
    let mut same: Vec<Option<usize>> = same.collect();
    let mut at = 0;
    while at < was.len() {
        let next = |at: &usize| was.get(*at).is_some_and(|word| goes_on(word.start));
        let end = (at + 1..).find(|at| !next(at)).unwrap_or(was.len());
        let one = &mut same[at..end];
        let together = one.windows(2).all(|pair| match pair {
            [Some(before), Some(after)] => before + 1 == *after,
            _ => false,
        });
        if !together {
            one.fill(None);
        }
        at = end;
    }

    // Between one that stands for another and the next, what is gone and what has come.
    let pairs = stands.iter().enumerate();
    let pairs = pairs.filter_map(|(at, other)| Some((at, (*other)?)));
    let begins = |words: &[Range<usize>], at: usize, text: &str| {
        words.get(at).map_or(text.len(), |word| word.start)
    };
    let mut out = Vec::with_capacity(is.len());
    let (mut gone, mut come) = (0, 0);
    for (at, other) in pairs.chain([(was.len(), is.len())]) {
        let place = begins(&was, gone, old)..begins(&was, at, old);
        let said = begins(&is, come, new)..begins(&is, other, new);
        let mut styles = styled(old, place, new.get(said).unwrap_or_default()).into_iter();
        for word in is.get(come..other).unwrap_or_default() {
            let letters = new.get(word.clone()).unwrap_or_default().chars().count();
            out.push(Word {
                of: word.clone(),
                was: Was::Other(styles.by_ref().take(letters).collect()),
            });
        }
        if let (Some(own), Some(word)) = (was.get(at), is.get(other)) {
            let says = new.get(word.clone()).unwrap_or_default();
            out.push(Word {
                of: word.clone(),
                was: match same.get(at).copied().flatten() {
                    Some(_) => Was::Same(own.start),
                    None => Was::Other(styled(old, own.clone(), says)),
                },
            });
        }
        (gone, come) = (at + 1, other + 1);
    }
    out
}

/// For each character of `new`, which stands in the place of the bytes `gone` of
/// `old`, the byte of the one it is set as: the one it stands for, by what the two
/// begin and end alike with; what stands for none as the first that is taken out, or
/// where none is as the one before it, at the beginning of a word as the one after it
/// there. Where no byte is gone the one before is what stands before all of `new`, and
/// at the very beginning of `old` the first of that.
fn styled(old: &str, gone: Range<usize>, new: &str) -> Vec<usize> {
    let letters = old.get(gone.clone()).unwrap_or_default().char_indices();
    let was: Vec<(usize, char)> = letters.map(|(at, c)| (gone.start + at, c)).collect();
    let is: Vec<char> = new.chars().collect();
    let alike = |((_, a), b): &(&(usize, char), &char)| a == *b;
    let begin = was.iter().zip(&is).take_while(alike).count();
    let backwards = was[begin..].iter().rev().zip(is[begin..].iter().rev());
    let end = backwards.take_while(alike).count();

    let place = |at: usize| was.get(at).map_or(gone.end, |(at, _)| *at);
    let mut other = place(begin);
    if was.is_empty() {
        let before = old.get(..other).unwrap_or_default();
        other -= before.chars().next_back().map_or(0, char::len_utf8);
    } else if begin + end == was.len() {
        other = place(begin.saturating_sub(1));
    }
    let each = (0..is.len()).map(|at| {
        if at < begin {
            place(at)
        } else if at + end >= is.len() {
            place(was.len() + at - is.len())
        } else {
            other
        }
    });
    each.collect()
}

/// How often what stands between words that are the same is compared by the words
/// that stand once in it, over and over: past any two texts of which one was made out
/// of the other.
const DEEPEST: usize = 32;

/// How many pairs of words of two texts are looked at for what they have in common: past
/// what two paragraphs of a thousand words each have.
const LOOKED_AT: usize = 1 << 20;

/// How many letters of a word are, from either end.
const LETTERS: usize = 32;

/// What words of two texts that are not the same have in common.
struct Likeness<'t> {
    old: (&'t str, &'t [Range<usize>]),
    new: (&'t str, &'t [Range<usize>]),
    /// How many pairs may yet be looked at.
    left: usize,
}

impl Likeness<'_> {
    /// Which words of `was` and `is`, stretches of the two texts, stand for each other: in
    /// one order, those that have the most letters alike together, of as many the first.
    /// None where there are too many to look at.
    fn pairs(&mut self, was: Range<usize>, is: Range<usize>) -> Vec<(usize, usize)> {
        let (rows, columns) = (was.len() + 1, is.len() + 1);
        let looked_at = was.len().saturating_mul(is.len());
        if looked_at == 0 || looked_at > self.left {
            return Vec::new();
        }
        self.left -= looked_at;
        let (old, new) = (
            letters(self.old, was.clone()),
            letters(self.new, is.clone()),
        );
        let like = |row: usize, column: usize| match (old.get(row), new.get(column)) {
            (Some(a), Some(b)) => alike(a, b),
            _ => 0,
        };
        // The most that the words from each on have.
        let mut most = vec![0; rows * columns];
        for row in (0..was.len()).rev() {
            for column in (0..is.len()).rev() {
                let place = row * columns + column;
                let paired = like(row, column) + most[place + columns + 1];
                most[place] = paired.max(most[place + 1]).max(most[place + columns]);
            }
        }
        let mut out = Vec::new();
        let (mut row, mut column) = (0, 0);
        while row < was.len() && column < is.len() {
            let place = row * columns + column;
            let own = like(row, column);
            if own > 0 && most[place] == own + most[place + columns + 1] {
                out.push((was.start + row, is.start + column));
                (row, column) = (row + 1, column + 1);
            } else if most[place] == most[place + 1] {
                column += 1;
            } else {
                row += 1;
            }
        }
        out
    }
}

/// The letters of the words `of` of a text, in lower case; white space has none.
fn letters((text, words): (&str, &[Range<usize>]), of: Range<usize>) -> Vec<Vec<char>> {
    let words = words.get(of).unwrap_or_default().iter();
    let letters = words.map(|word| {
        let said = text.get(word.clone()).unwrap_or_default().chars();
        let said = said.filter(|c| !is_space(*c));
        said.flat_map(char::to_lowercase).collect()
    });
    letters.collect()
}

/// How much two words are like each other: twice as many letters as they begin and end
/// alike with, and one more where they are of the same letters.
fn alike(a: &[char], b: &[char]) -> usize {
    let same = |(a, b): &(&char, &char)| a == b;
    let begin = a.iter().zip(b).take(LETTERS).take_while(same).count();
    let (rest, other) = (a[begin..].iter().rev(), b[begin..].iter().rev());
    let end = rest.zip(other).take(LETTERS).take_while(same).count();
    match begin + end {
        0 => 0,
        letters => 2 * letters + usize::from(a == b),
    }
}

/// Which of `new` stands for each of `old`, where one does: those the two begin with and
/// end in, those between that stand once in each and in one order, and so on between
/// those. Where no more are the same, those that are most like each other; and of what is
/// left between two of all these the ones at the same place, where there are as many, that
/// are the same.
fn matched(old: &[usize], new: &[usize], likeness: &mut Likeness<'_>) -> Vec<Option<usize>> {
    let mut out = vec![None; old.len()];
    let mut left = vec![(0..old.len(), 0..new.len(), DEEPEST)];
    while let Some((mut was, mut is, deeper)) = left.pop() {
        while !was.is_empty() && !is.is_empty() && old[was.start] == new[is.start] {
            out[was.start] = Some(is.start);
            (was.start, is.start) = (was.start + 1, is.start + 1);
        }
        while !was.is_empty() && !is.is_empty() && old[was.end - 1] == new[is.end - 1] {
            (was.end, is.end) = (was.end - 1, is.end - 1);
            out[was.end] = Some(is.end);
        }
        let mut deeper = deeper;
        let mut stands = match deeper {
            0 => Vec::new(),
            _ => once_in_each((old, was.clone()), (new, is.clone())),
        };
        if stands.is_empty() && deeper > 0 {
            stands = likeness.pairs(was.clone(), is.clone());
            // Between two of those nothing is like anything.
            deeper = 1;
        }
        if stands.is_empty() {
            for (at, other) in was.clone().zip(is.clone()) {
                if was.len() == is.len() && old[at] == new[other] {
                    out[at] = Some(other);
                }
            }
            continue;
        }
        let end = (was.end, is.end);
        for (at, other) in stands.into_iter().chain([end]) {
            left.push((was.start..at, is.start..other, deeper - 1));
            if (at, other) != end {
                out[at] = Some(other);
            }
            (was.start, is.start) = (at + 1, other + 1);
        }
    }
    out
}

/// The words that stand once in either of two stretches of words, each by its places
/// in the two: the most that stand in one order.
fn once_in_each(
    (old, was): (&[usize], Range<usize>),
    (new, is): (&[usize], Range<usize>),
) -> Vec<(usize, usize)> {
    // How often each stands in the two, and where last.
    let mut places: HashMap<usize, [(usize, usize); 2]> = HashMap::new();
    for (side, (words, of)) in [(old, was), (new, is)].into_iter().enumerate() {
        for at in of {
            let (often, last) = &mut places.entry(words[at]).or_default()[side];
            (*often, *last) = (*often + 1, at);
        }
    }
    let once = places.into_values().filter_map(|places| match places {
        [(1, at), (1, other)] => Some((at, other)),
        _ => None,
    });
    let mut once: Vec<(usize, usize)> = once.collect();
    crate::sort::ascending(&mut once);

    // The longest that goes up in the other: for each length the one with the least
    // end, and what comes before each.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(once.len());
    for (at, (_, other)) in once.iter().enumerate() {
        let length = ends.partition_point(|end| once[*end].1 < *other);
        before.push(length.checked_sub(1).map(|shorter| ends[shorter]));
        match ends.get_mut(length) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut out = Vec::with_capacity(ends.len());
    let mut last = ends.last().copied();
    while let Some(at) = last {
        out.push(once[at]);
        last = before[at];
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of `new`, those that are of `old` in brackets, each with where it was,
    /// and of the others each character with the one it is set as.
    fn shown(old: &str, new: &str) -> Vec<String> {
        let compared = compared(old, new, |_| false);
        let whole: String = compared.iter().map(|word| &new[word.of.clone()]).collect();
        assert_eq!(whole, new, "every byte is of one word");
        let shown = compared.iter().map(|word| match &word.was {
            Was::Same(at) => {
                let same = &new[word.of.clone()];
                assert_eq!(old.get(*at..at + same.len()), Some(same));
                format!("[{same}]")
            }
            Was::Other(styles) => {
                assert_eq!(styles.len(), new[word.of.clone()].chars().count());
                let as_one = |at: &usize| old[*at..].chars().next().unwrap_or('?');
                let styles: String = styles.iter().map(as_one).collect();
                format!("{}={styles}", &new[word.of.clone()])
            }
        });
        shown.collect()
    }

    /// Words are told apart by where a line may end, and the white space between two
    /// is no part of either.
    #[test]
    fn a_word_goes_to_where_a_line_may_end() {
        let cut = |text: &'static str| -> Vec<&str> {
            words(text).into_iter().map(|word| &text[word]).collect()
        };
        assert_eq!(cut("Two  words."), ["Two", "  ", "words."]);
        assert_eq!(cut(" a \n\nb"), [" ", "a", " ", "\n", "\n", "b"]);
        // Whatever ends a line, a carriage return and its line feed as one.
        assert_eq!(
            cut("a\r\n b\u{2028}c\u{B}\r\u{85}"),
            ["a", "\r\n", " ", "b", "\u{2028}", "c", "\u{B}", "\r", "\u{85}"]
        );
        assert_eq!(
            cut("well-known soft\u{AD}ly a\u{A0}b"),
            ["well-", "known", " ", "soft\u{AD}", "ly", " ", "a\u{A0}b"]
        );
        assert_eq!(
            cut("\u{4F7F}\u{7528}\u{8005}\u{3002}"),
            ["\u{4F7F}", "\u{7528}", "\u{8005}\u{3002}"]
        );
        // A space with a mark over it is a letter like another.
        assert_eq!(cut("a \u{301}b c"), ["a \u{301}b", " ", "c"]);
        assert!(cut("").is_empty());
    }

    /// **What is the same is told from what is not, word by word**, whatever comes and
    /// goes between.
    #[test]
    fn two_texts_are_compared_by_their_words() {
        let old = "the quick brown fox jumps over the lazy dog";
        assert_eq!(
            shown(old, "the quick red fox jumps over the lazy dog"),
            [
                "[the]", "[ ]", "[quick]", "[ ]", "red=bbb", "[ ]", "[fox]", "[ ]", "[jumps]",
                "[ ]", "[over]", "[ ]", "[the]", "[ ]", "[lazy]", "[ ]", "[dog]"
            ]
        );
        // Words put in and words left out, each apart from the others.
        assert_eq!(
            shown("one two three four", "one three and four"),
            ["[one]", "[ ]", "[three]", " =e", "and=eee", "[ ]", "[four]"]
        );
        // The same words in another order: the most that stand in one.
        assert_eq!(
            shown("a b c d", "d a b c"),
            ["d=a", " =a", "[a]", "[ ]", "[b]", "[ ]", "[c]"]
        );
        // As many words as there were, each in the place of one.
        assert_eq!(
            shown("one of two or six of ten", "all of who in all of few"),
            [
                "all=ooo", "[ ]", "[of]", "[ ]", "who=tto", "[ ]", "in=oo", "[ ]", "all=sss",
                "[ ]", "[of]", "[ ]", "few=ttt"
            ]
        );
        assert_eq!(shown("", "new"), ["new=???"]);
        assert!(shown("gone", "").is_empty());
    }

    /// A word that is not the same stands for the one it is most like, and what is between
    /// two that do for what was: a label stays one, whatever it is made longer by.
    #[test]
    fn a_word_stands_for_the_one_it_is_most_like() {
        assert_eq!(
            shown("Name: A value", "Family name: Some value"),
            [
                "Family=NNNNNN",
                " =N",
                "name:=Name:",
                "[ ]",
                "Some=AAAA",
                "[ ]",
                "[value]"
            ]
        );
        assert_eq!(
            shown("Note: x y z", "The full footnotes: q z"),
            [
                "The=NNN",
                " =N",
                "full=NNNN",
                " =N",
                "footnotes:=NNNNNNNNN:",
                "[ ]",
                "q=x",
                "[ ]",
                "[z]"
            ]
        );
        // Of as many letters alike the word itself, and then the first.
        assert_eq!(
            shown("so a word or a word is", "so the words of a word are"),
            [
                "[so]",
                "[ ]",
                "the=aaa",
                "[ ]",
                "words=wordd",
                "[ ]",
                "of=or",
                "[ ]",
                "[a]",
                "[ ]",
                "[word]",
                "[ ]",
                "are=iii"
            ]
        );
        let long = |word: &str| [word; 2_000].join(" ");
        let compared = compared(&long("one"), &long("two"), |_| false);
        assert_eq!(compared.len(), 3_999, "past what is looked at");
    }

    /// Each character of a word set anew is set as the one it stands for, and what
    /// stands for none as what it takes the place of or comes after.
    #[test]
    fn a_new_character_is_set_as_an_old_one() {
        for (old, new, styles) in [
            ("abcdef", "abXYef", "abccef"),
            ("abef", "abXYef", "abbbef"),
            ("abcdef", "abef", "abef"),
            ("ab", "Xab", "aab"),
            ("ab", "abX", "abb"),
            ("aa", "aaa", "aaa"),
            ("abc", "xyz", "aaa"),
        ] {
            let got = styled(old, 0..old.len(), new).into_iter();
            let got: String = got.filter_map(|at| old[at..].chars().next()).collect();
            assert_eq!(got, styles, "{old} {new}");
            // Whatever stands before the word.
            let old = format!("- {old}");
            let got = styled(&old, 2..old.len(), new).into_iter();
            let got: String = got.filter_map(|at| old[at..].chars().next()).collect();
            assert_eq!(got, styles, "{old} {new}");
        }
        // Between two words, as what stands before.
        assert_eq!(styled("a b", 2..2, "x "), [1, 1]);
        assert_eq!(styled("\u{E9}b", 2..3, "x"), [2]);
        assert_eq!(styled("\u{E9}b", 2..2, "x"), [0]);
    }

    /// Words drawn as one are the same together, or none of them is.
    #[test]
    fn what_is_drawn_as_one_is_kept_as_one() {
        let old = "say the whole of it";
        // From `the` to `of` in one.
        let one = |at: usize| (5..16).contains(&at);
        let kept = |new: &str| -> Vec<String> {
            let words = compared(old, new, one).into_iter();
            let kept = words.filter(|word| matches!(word.was, Was::Same(_)));
            kept.map(|word| new[word.of].to_owned()).collect()
        };
        assert_eq!(
            kept("say the whole of it"),
            ["say", " ", "the", " ", "whole", " ", "of", " ", "it"]
        );
        assert_eq!(kept("say the half of it"), ["say", " ", " ", "it"]);
        assert_eq!(
            kept("so the whole of it"),
            [" ", "the", " ", "whole", " ", "of", " ", "it"]
        );
    }

    /// Texts that have nothing but words said over and over cost no more than they are
    /// long, and the words two ends of them have in common are the same.
    #[test]
    fn a_text_of_one_word_over_and_over_is_compared() {
        let old = "a b ".repeat(20_000);
        let new = format!("a b {}a b ", "b a ".repeat(20_000));
        let compared = compared(&old, &new, |_| false);
        let same = compared
            .iter()
            .filter(|word| matches!(word.was, Was::Same(_)));
        assert!(same.count() >= 8);
    }
}
