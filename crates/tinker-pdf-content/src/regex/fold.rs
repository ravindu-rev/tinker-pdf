//! A pattern folded to meet a page's text (`docs/design/regex-search.md`,
//! "Folding a pattern").
//!
//! A page search reads the page in one of four folds: each glyph's text
//! lower-cased by `str::to_lowercase` unless case is significant, then its
//! diacritics removed unless they are. A pattern is compiled once for each
//! fold, and each character it names is taken to its **image** in that fold:
//! the character lower-cased on its own (`char::to_lowercase`, which is what
//! `str::to_lowercase` gives a glyph of one character), then its diacritics
//! removed as [`crate::search::fold_diacritics`] removes them. An image is one
//! character, several in a row (`İ` lower-cased is `i` and U+0307), or none
//! (U+0301 without diacritics).
//!
//! An image is computed from the short lists of what each fold changes —
//! `PATTERN_LOWER`, every character `char::to_lowercase` changes, which
//! `build.rs` writes from the build's own lower-casing, and the diacritic
//! tables `fold_diacritics` reads — and never by walking a range's
//! characters: a range's images are its characters outside the lists, each
//! its own, and the images of those inside.

use std::sync::OnceLock;

use super::compile::{merged, Ranges, PATTERN_DIGIT, PATTERN_LOWER, PATTERN_SPACE, PATTERN_WORD};
use crate::search::{unaccent, Fold, DIACRITIC_MARKS, FOLD_MANY, FOLD_ONE};

/// What a set of characters folds to: the images of one character, as
/// sorted, merged ranges, and the longer images, sorted, each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Images {
    /// The characters that are some member's one-character image.
    pub(super) one: Vec<(u32, u32)>,
    /// The images of several characters, in order.
    pub(super) longer: Vec<Box<[char]>>,
}

impl Images {
    /// Adds the image of `c` under `fold`.
    pub(super) fn add_char(&mut self, c: char, fold: Fold) {
        let mut buffer = Vec::new();
        image(c, fold, &mut buffer);
        self.add_image(&buffer);
    }

    /// Adds the images of every character from `first` to `last`, both
    /// included, under `fold`: the characters the fold leaves alone as they
    /// are, and the image of each it changes.
    pub(super) fn add_range(&mut self, first: u32, last: u32, fold: Fold) {
        if first > last {
            return;
        }
        if fold == Fold::Exact {
            self.one.push((first, last));
            return;
        }
        let mut from = first;
        let mut buffer = Vec::new();
        for (a, b) in changed(first, last, fold) {
            if a > from {
                self.one.push((from, a - 1));
            }
            for code in a..=b {
                if let Some(c) = char::from_u32(code) {
                    image(c, fold, &mut buffer);
                    self.add_image(&buffer);
                }
            }
            match b.checked_add(1) {
                Some(after) => from = after,
                None => return,
            }
        }
        if from <= last {
            self.one.push((from, last));
        }
    }

    /// Adds one image: nothing for an empty one, a character for one of one,
    /// a longer image otherwise.
    fn add_image(&mut self, image: &[char]) {
        match image {
            [] => {}
            [c] => self.one.push((u32::from(*c), u32::from(*c))),
            longer => self.longer.push(longer.into()),
        }
    }

    /// The images sorted and merged, each longer image once.
    pub(super) fn finished(mut self) -> Images {
        self.one = merged(self.one);
        self.longer.sort();
        self.longer.dedup();
        self
    }
}

/// The image of `c` under `fold`, into `out`, which is cleared first.
pub(super) fn image(c: char, fold: Fold, out: &mut Vec<char>) {
    out.clear();
    match (fold, lowered(c)) {
        (Fold::Exact, _) => out.push(c),
        (Fold::Lower, Some(parts)) => out.extend_from_slice(parts),
        (Fold::Lower, None) => out.push(c),
        (Fold::Unaccented, _) | (Fold::LowerUnaccented, None) => unaccent(c, |d| out.push(d)),
        (Fold::LowerUnaccented, Some(parts)) => {
            for &part in parts {
                unaccent(part, |d| out.push(d));
            }
        }
    }
}

/// `c` lower-cased, as `PATTERN_LOWER` lists it, where lower-casing changes
/// it; `None` where it does not.
fn lowered(c: char) -> Option<&'static [char]> {
    PATTERN_LOWER
        .binary_search_by_key(&c, |&(from, _)| from)
        .ok()
        .and_then(|at| PATTERN_LOWER.get(at))
        .map(|&(_, to)| to)
}

/// The characters from `first` to `last` that `fold` changes, as sorted,
/// merged ranges: the keys of the lists the fold reads that fall between
/// them.
fn changed(first: u32, last: u32, fold: Fold) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let within = |code: u32| (first..=last).contains(&code);
    if matches!(fold, Fold::Lower | Fold::LowerUnaccented) {
        let from = PATTERN_LOWER.partition_point(|&(c, _)| u32::from(c) < first);
        out.extend(
            PATTERN_LOWER
                .get(from..)
                .unwrap_or(&[])
                .iter()
                .map(|&(c, _)| u32::from(c))
                .take_while(|&code| within(code))
                .map(|code| (code, code)),
        );
    }
    if matches!(fold, Fold::Unaccented | Fold::LowerUnaccented) {
        let from = DIACRITIC_MARKS.partition_point(|&(_, end)| end < first);
        for &(a, b) in DIACRITIC_MARKS.get(from..).unwrap_or(&[]) {
            if a > last {
                break;
            }
            out.push((a.max(first), b.min(last)));
        }
        let from = FOLD_ONE.partition_point(|&(c, _)| u32::from(c) < first);
        out.extend(
            FOLD_ONE
                .get(from..)
                .unwrap_or(&[])
                .iter()
                .map(|&(c, _)| u32::from(c))
                .take_while(|&code| within(code))
                .map(|code| (code, code)),
        );
        let from = FOLD_MANY.partition_point(|&(c, _)| u32::from(c) < first);
        out.extend(
            FOLD_MANY
                .get(from..)
                .unwrap_or(&[])
                .iter()
                .map(|&(c, _)| u32::from(c))
                .take_while(|&code| within(code))
                .map(|code| (code, code)),
        );
    }
    merged(out)
}

/// One of the three tables a shorthand reads, before it is complemented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Table {
    /// `\d`'s, `General_Category` `Nd`.
    Digit,
    /// `\w`'s, UTS #18 Annex C's word class.
    Word,
    /// `\s`'s, `White_Space`.
    Space,
}

impl Table {
    /// The table as the vendored UCD gives it.
    fn ranges(self) -> Ranges {
        match self {
            Table::Digit => PATTERN_DIGIT,
            Table::Word => PATTERN_WORD,
            Table::Space => PATTERN_SPACE,
        }
    }

    /// Where its folded images are kept.
    const fn index(self) -> usize {
        match self {
            Table::Digit => 0,
            Table::Word => 1,
            Table::Space => 2,
        }
    }
}

/// The images of a shorthand's table under each fold but the exact one,
/// each computed the first time a pattern asks for it and kept: a function
/// of the vendored tables and the build's lower-casing alone.
static FOLDED: [[OnceLock<Images>; 3]; 3] = [const { [const { OnceLock::new() }; 3] }; 3];

/// The characters that are the one-character image of a member of `table`
/// under `fold`, as sorted, merged ranges: the table itself where nothing is
/// folded.
pub(super) fn table_one(table: Table, fold: Fold) -> Ranges {
    match folded(table, fold) {
        Some(images) => &images.one,
        None => table.ranges(),
    }
}

/// The longer images of `table`'s members under `fold`: none where nothing
/// is folded.
pub(super) fn table_longer(table: Table, fold: Fold) -> &'static [Box<[char]>] {
    folded(table, fold).map_or(&[], |images| &images.longer)
}

/// The images of `table`'s members under `fold`, computed now where no
/// pattern has asked for them; `None` for the exact fold, which folds
/// nothing.
fn folded(table: Table, fold: Fold) -> Option<&'static Images> {
    let slot = FOLDED
        .get(fold.index().checked_sub(1)?)?
        .get(table.index())?;
    Some(slot.get_or_init(|| {
        let mut images = Images::default();
        for &(first, last) in table.ranges() {
            images.add_range(first, last, fold);
        }
        images.finished()
    }))
}
