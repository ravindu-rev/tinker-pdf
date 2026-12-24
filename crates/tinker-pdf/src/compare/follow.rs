//! What stands on a page of one version of a document, found in another: what
//! [`crate::review::migrate`] has the comments go by.
//!
//! The two versions are read into words and compared as [`Document::compare_text`] does.
//! [`Followed`] takes words of the old one from its page, by what is over them or beside
//! them, and says where the new one has them.
//!
//! # Under and over
//!
//! A text markup is over the words that its quadrilaterals cover the middle of, across
//! their line, and enough of along it ([`Followed::under`]); of one that it covers in part
//! it is over that part. Anything else is over the words whose middles are in it, or that
//! its own middle is in ([`Followed::inside`]), and what is over none is by the nearest
//! block of its page ([`Followed::by`]).
//!
//! # What became of them
//!
//! Words that both versions have are where the comparison found them, moved or not. What
//! stands between two of them that stood together is of the same text, and so is what the
//! new version has in the place of words that are gone ([`Followed::now`]).
//!
//! # A page with no text
//!
//! A line that stands on such a page and on no other, a title under a drawing, says which it
//! is. Where there is none, it is the page with as many like it before it, counted from the
//! nearest page that both versions are known to have, where they have as many of them there
//! ([`Followed::bare_page`]).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::Quad;

use super::read::{self, Flow, Line, Reading, Spot};
use super::text::{self, Found, Instead};
use super::CompareWarning;
use crate::annotations::Point;
use crate::Document;

/// A rectangle: its left side, its bottom, its right side and its top.
pub(crate) type Sides = (f64, f64, f64, f64);

/// Words of the old version, by their numbers, each with how much of it is meant: from
/// where to where along it as it is read, all of it being from 0 to 1.
pub(crate) type Words = BTreeMap<usize, [f64; 2]>;

/// All of a word.
const WHOLE: [f64; 2] = [0.0, 1.0];

/// How many words are looked at for all that is followed, one as often as something is asked
/// of its page: more than any review asks, and a few seconds.
const MOST_LOOKED_AT: usize = 1 << 28;

/// How much of a word's end may be left uncovered by what is over all of the word, as a share
/// of the height of its line: less than any letter is wide.
const SLIVER: f64 = 0.15;

/// How far past the side of a block, as a share of the height of its line, what is still at
/// the word that the line starts or ends with is.
const AT_ITS_END: f64 = 0.5;

/// How far apart two points are that are one, in points: past what rounding a file's numbers
/// comes to, and less than can be seen.
const ALIKE: f64 = 0.05;

/// Two versions of a document, and where the words of the old one are in the new one.
pub(crate) struct Followed {
    old: Reading,
    new: Reading,
    /// For each word of the old version, where the new one has it.
    to: Vec<Option<Found>>,
    /// The words of the new version that the old one has too.
    is_old: Vec<bool>,
    /// The words that others took the place of, and for each word which of these it is in.
    instead: Vec<Instead>,
    replaced: BTreeMap<usize, usize>,
    /// The words that are drawn on each page of the old version.
    on: BTreeMap<u32, Vec<usize>>,
    /// Those of the lines on pages that nothing else is known of, which other pages have too:
    /// they do not say which page theirs is.
    running: BTreeSet<usize>,
    /// The first and the last page of the new version that has words of the text of each
    /// page, or of a line that is its own.
    pages: BTreeMap<u32, (u32, u32)>,
    /// The pages of the old version and of the new one that have neither.
    bare: [Vec<u32>; 2],
    /// How many more words are looked at.
    left: Cell<usize>,
    /// What the comparison could not promise.
    pub(crate) warnings: Vec<CompareWarning>,
}

/// That what is asked for takes more than is left to look at.
#[derive(Debug)]
pub(crate) struct Spent;

/// The text that words of the old version are now, on one page.
pub(crate) struct Passage {
    pub(crate) page: u32,
    /// Where it is: a quad for each stretch of it along a line.
    pub(crate) quads: Vec<Quad>,
    /// How it went, where all of it is there and went as one.
    pub(crate) together: Option<Motion>,
    /// Whether all of the words are there.
    pub(crate) whole: bool,
}

/// What words of the old version that something is drawn round are now, on one page.
pub(crate) struct Surroundings {
    pub(crate) page: u32,
    /// The rectangle round them as they were, and as they are.
    was: Sides,
    is: Sides,
    /// By how many quarter turns their lines are turned.
    quarters: u8,
    pub(crate) together: Option<Motion>,
    pub(crate) whole: bool,
}

impl Surroundings {
    /// The rectangle as far round the words now as `rect` was round them, where that is
    /// one.
    pub(crate) fn round(&self, rect: Sides) -> Option<Sides> {
        let (was, is) = (self.was, self.is);
        // Beyond their left side, their bottom, their right side and their top, each of
        // which a quarter turn makes the next.
        let mut beyond = [
            was.0 - rect.0,
            was.1 - rect.1,
            rect.2 - was.2,
            rect.3 - was.3,
        ];
        beyond.rotate_right(usize::from(self.quarters % 4));
        let [left, below, right, above] = beyond;
        let round = (is.0 - left, is.1 - below, is.2 + right, is.3 + above);
        (round.0 < round.2 && round.1 < round.3).then_some(round)
    }
}

/// What becomes of something that is over no text of its page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum By {
    /// It goes with the text that it is by, or, on a page with none, with its page.
    With(Motion),
    /// It goes with what the new version has in the place of the text that it is by.
    Instead(Motion),
    /// The text that it is by is gone.
    Gone,
    /// Its page has no text, and nothing says which one it is.
    NoText,
}

/// How something goes from a page of the old version to one of the new.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Motion {
    /// The page of the new version.
    pub(crate) page: u32,
    /// A point of the old page, and where it is on the new one.
    pub(crate) from: Point,
    pub(crate) to: Point,
    /// By how many quarter turns, counter-clockwise, it is turned.
    pub(crate) quarters: u8,
}

impl Motion {
    /// To page `page`, and `shift` from where it was.
    pub(crate) fn onto(page: u32, shift: Point) -> Motion {
        Motion {
            page,
            from: (0.0, 0.0),
            to: shift,
            quarters: 0,
        }
    }

    /// That of a piece of a word from where it was to where it is.
    fn between((was, is): (Spot<'_>, Spot<'_>)) -> Motion {
        Motion {
            page: is.line.page,
            from: was.start(),
            to: is.start(),
            quarters: quarters(was.line, is.line),
        }
    }

    /// Where `point` goes.
    pub(crate) fn of(&self, point: Point) -> Point {
        let (across, up) = (point.0 - self.from.0, point.1 - self.from.1);
        let (across, up) = match self.quarters {
            0 => (across, up),
            1 => (-up, across),
            2 => (-across, -up),
            _ => (up, -across),
        };
        (self.to.0 + across, self.to.1 + up)
    }

    /// How far `point` goes.
    pub(crate) fn shift(&self, point: Point) -> Point {
        let (from, to) = match self.quarters {
            0 => (self.from, self.to),
            _ => (point, self.of(point)),
        };
        (to.0 - from.0, to.1 - from.1)
    }
}

/// The words of the new version that some of the old one are.
struct Now {
    /// Each with the part of the comparison it is of and how much of it is meant.
    words: BTreeMap<usize, (u32, [f64; 2])>,
    /// Whether the new version has every one that was asked of, and nothing else is among
    /// them.
    is_same: bool,
    /// Whether it has every one that was asked of.
    whole: bool,
}

impl Followed {
    /// Compares the text of `old` with that of `new`, both of which can be read.
    pub(crate) fn of(old: &Document, new: &Document) -> Followed {
        let (lexicon, old, new) = read::both(old, new);
        let fates = text::fates(&lexicon, &old, &new);
        let mut is_old = vec![false; new.words.len()];
        let mut on: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut pages: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        for (word, found) in fates.to.iter().enumerate() {
            let mut last = None;
            for spot in old.spots(word) {
                if last.replace(spot.line.page) != Some(spot.line.page) {
                    on.entry(spot.line.page).or_default().push(word);
                }
            }
            let Some(found) = found else { continue };
            if let Some(slot) = is_old.get_mut(found.word) {
                *slot = true;
            }
            let both = old.page(word).zip(new.page(found.word));
            if let Some((page, other)) = both.filter(|_| found.part != fates.standing) {
                let span = pages.entry(page).or_insert((other, other));
                *span = (span.0.min(other), span.1.max(other));
            }
        }
        let mut replaced = BTreeMap::new();
        for (at, instead) in fates.instead.iter().enumerate() {
            replaced.extend(instead.old.iter().map(|word| (*word, at)));
        }
        for (page, other) in &fates.own.shared {
            pages.entry(*page).or_insert((*other, *other));
        }
        let text = [&old, &new].map(pages_of_text);
        let running = old.flow(Flow::Aside).filter(|word| {
            let page = old.page(*word);
            let is_known = page.is_some_and(|page| pages.contains_key(&page));
            !is_known && !fates.own.words.contains(word)
        });
        let running = crate::sort::set(running);
        let bare = [(&old, 0usize), (&new, 1)].map(|(reading, at)| {
            let is_bare =
                |page: &u32| !text[at].contains(page) && !fates.own.pages[at].contains(page);
            (0..reading.pages).filter(is_bare).collect()
        });
        let warnings = text::warnings([&old, &new], fates.cuts);
        Followed {
            old,
            new,
            to: fates.to,
            is_old,
            instead: fates.instead,
            replaced,
            on,
            running,
            pages,
            bare,
            left: Cell::new(MOST_LOOKED_AT),
            warnings,
        }
    }

    /// Whether page `page` of the old version was read.
    pub(crate) fn has_read(&self, page: u32) -> bool {
        self.old.unread.is_none_or(|unread| page < unread)
    }

    /// Whether all of the new version was read, so that what it does not have it is known not
    /// to have.
    pub(crate) fn has_read_all(&self) -> bool {
        self.new.unread.is_none()
    }

    /// The words of page `page` that `quads` are over, and how much of each: those whose
    /// middle across their line one of them covers, with half of the word's length on that
    /// line or half the line's height along it. Where there is none, the one word they cover
    /// the most of.
    pub(crate) fn under(&self, page: u32, quads: &[Quad]) -> Result<Words, Spent> {
        let on = self.on.get(&page).map_or(&[][..], Vec::as_slice);
        self.look(on.len().saturating_mul(quads.len()))?;
        let mut found = Words::new();
        let mut most: Option<(f64, usize, [f64; 2])> = None;
        for word in on {
            for quad in quads {
                let Some(covered) = self.covered(*word, page, quad) else {
                    continue;
                };
                if covered.is_over {
                    let part = found.entry(*word).or_insert(covered.part);
                    *part = [part[0].min(covered.part[0]), part[1].max(covered.part[1])];
                } else if most.is_none_or(|(area, ..)| covered.area > area) {
                    most = Some((covered.area, *word, covered.part));
                }
            }
        }
        if let (true, Some((_, word, part))) = (found.is_empty(), most) {
            found.insert(word, part);
        }
        Ok(found)
    }

    /// How much of the word `word`, as far as it is drawn on page `page`, `quad` covers.
    fn covered(&self, word: usize, page: u32, quad: &Quad) -> Option<Covered> {
        let length = |(from, to): (f64, f64)| to - from;
        let all: f64 = (self.old.spots(word))
            .map(|spot| length(spot.line.extent(spot.quad)))
            .sum();
        let mut before = 0.0;
        let mut out: Option<Covered> = None;
        for spot in self.old.spots(word) {
            let along = spot.line.extent(spot.quad);
            let share = |at: f64| if all > 0.0 { at / all } else { 1.0 };
            let start = share(before);
            before += length(along);
            if spot.line.page != page {
                continue;
            }
            let across = spot.line.extent_across(spot.quad);
            let (over, over_across) = (spot.line.extent(quad), spot.line.extent_across(quad));
            let from = along.0.max(over.0);
            let to = along.1.min(over.1);
            let height = length(across);
            let up = across.1.min(over_across.1) - across.0.max(over_across.0);
            if !(from < to && up > 0.0) {
                continue;
            }
            // What is left of it at its two ends, but for less than can be meant.
            let snapped = |left: f64| if left < SLIVER * height { 0.0 } else { left };
            let (near, far) = (snapped(from - along.0), snapped(along.1 - to));
            let (first, last) = if spot.back { (far, near) } else { (near, far) };
            let part = [start + share(first), share(before) - share(last)];
            let middle = (across.0 + across.1) / 2.0;
            let is_over = (over_across.0..=over_across.1).contains(&middle)
                && 2.0 * (to - from) >= length(along).min(height);
            let covered = out.get_or_insert(Covered {
                part,
                area: 0.0,
                is_over: false,
            });
            // One piece that it is over decides over one that it only touches.
            if is_over && !covered.is_over {
                (covered.part, covered.is_over) = (part, true);
            } else if is_over == covered.is_over {
                covered.part = [covered.part[0].min(part[0]), covered.part[1].max(part[1])];
            }
            covered.area += (to - from) * up;
        }
        out
    }

    /// The words of page `page` that `rect` is over: those whose middle, on one of their
    /// lines, is in it, or that its own is in.
    pub(crate) fn inside(&self, page: u32, rect: Sides) -> Result<Words, Spent> {
        let on = self.on.get(&page).map_or(&[][..], Vec::as_slice);
        self.look(on.len())?;
        let has_middle = |(x0, y0, x1, y1): Sides, of: Sides| {
            let (x, y) = ((of.0 + of.2) / 2.0, (of.1 + of.3) / 2.0);
            (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        };
        let is_inside = |word: &&usize| {
            let mut spots = self.old.spots(**word);
            spots.any(|spot| {
                let word = spot.quad.bounds();
                spot.line.page == page && (has_middle(rect, word) || has_middle(word, rect))
            })
        };
        let words = on.iter().filter(is_inside);
        Ok(crate::sort::map(words.map(|word| (*word, WHOLE))))
    }

    /// Whether the new version has every one of `words`.
    pub(crate) fn has_all(&self, words: &Words) -> bool {
        words.keys().all(|word| self.found(*word).is_some())
    }

    /// What `words` are in the new version: the words that it has of them; what it has
    /// between two of them that nothing else stood between, in the block of one of the two;
    /// and what it has in the place of others, where all it is in the place of is of them.
    fn now(&self, words: &Words) -> Result<Now, Spent> {
        self.look(words.len())?;
        let mut found: BTreeMap<usize, (u32, [f64; 2])> = BTreeMap::new();
        let mut gone = BTreeSet::new();
        let mut last: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        for (word, part) in words {
            let Some(there) = self.found(*word) else {
                gone.insert(self.replaced.get(word).copied());
                continue;
            };
            found.insert(there.word, (there.part, *part));
            let Some((before, other)) = last.insert(there.part, (*word, there.word)) else {
                continue;
            };
            if words.range(before + 1..*word).count() < *word - before - 1 {
                continue;
            }
            let between = other + 1..there.word;
            self.look(between.len())?;
            let block = |at: usize| self.new.words.get(at).map(|word| word.block);
            let ends = [block(other), block(there.word)];
            for at in between {
                if self.is_old.get(at) == Some(&false) && ends.contains(&block(at)) {
                    found.insert(at, (there.part, WHOLE));
                }
            }
        }
        for instead in gone.iter().flatten().filter_map(|at| self.instead.get(*at)) {
            self.look(instead.old.len() + instead.new.len())?;
            if instead.old.iter().all(|word| words.contains_key(word)) {
                let new = instead.new.iter();
                found.extend(new.map(|word| (*word, (instead.part, WHOLE))));
            }
        }
        Ok(Now {
            is_same: gone.is_empty() && found.len() == words.len(),
            whole: gone.is_empty(),
            words: found,
        })
    }

    /// The text that `words` are now: as much of it as is on page `page`, or on the page that
    /// has the most of it. `None` where nothing is.
    pub(crate) fn passage(
        &self,
        words: &Words,
        page: Option<u32>,
    ) -> Result<Option<Passage>, Spent> {
        let now = self.now(words)?;
        let page_of = |word: &usize| self.new.page(*word);
        let most_on = || most(now.words.keys().filter_map(page_of));
        let Some(page) = page.or_else(most_on) else {
            return Ok(None);
        };
        let there = now
            .words
            .iter()
            .filter(|(word, _)| page_of(word) == Some(page));
        let all_there = now.words.keys().all(|word| page_of(word) == Some(page));
        let regions = self
            .new
            .regions_of(there.map(|(word, (_, part))| (*word, *part)));
        let on_page = regions.into_iter().filter(|region| region.page == page);
        let quads = on_page.map(|region| region.quad).filter(has_area);
        let quads: Vec<Quad> = quads.collect();
        if quads.is_empty() {
            return Ok(None);
        }
        let is_same = now.is_same && all_there;
        Ok(Some(Passage {
            page,
            quads,
            together: is_same.then(|| self.together(words.keys())).flatten(),
            whole: now.whole && all_there,
        }))
    }

    /// What `words`, of page `page`, are now, round which something is drawn: as much of them
    /// as is of one stretch of the text and on one page, that there is the most of. `None`
    /// where nothing is.
    pub(crate) fn around(&self, page: u32, words: &Words) -> Result<Option<Surroundings>, Spent> {
        let now = self.now(words)?;
        let place =
            |(word, (part, _)): (&usize, &(u32, [f64; 2]))| Some((self.new.page(*word)?, *part));
        let Some((there, part)) = most(now.words.iter().filter_map(place)) else {
            return Ok(None);
        };
        let of_it = now
            .words
            .iter()
            .filter(|one| place(*one) == Some((there, part)));
        let of_it: Vec<usize> = of_it.map(|(word, _)| *word).collect();
        let was = bounds(&self.old, words.keys().copied(), page);
        let is = bounds(&self.new, of_it.iter().copied(), there);
        let Some((was, is)) = was.zip(is) else {
            return Ok(None);
        };
        let all_there = of_it.len() == now.words.len();
        let is_same = now.is_same && all_there;
        let found = words
            .keys()
            .find_map(|word| Some((*word, self.found(*word)?.word)));
        let turned = found.and_then(|(word, there)| {
            let (was, is) = (self.old.spots(word).next()?, self.new.spots(there).next()?);
            Some(quarters(was.line, is.line))
        });
        Ok(Some(Surroundings {
            page: there,
            was,
            is,
            quarters: turned.unwrap_or(0),
            together: is_same.then(|| self.together(words.keys())).flatten(),
            whole: now.whole && all_there,
        }))
    }

    /// How all of `words` went, where each did as the others: to one page, by one distance
    /// and one turn, as large as they were.
    fn together<'w>(&self, words: impl Iterator<Item = &'w usize>) -> Option<Motion> {
        let mut all: Option<Motion> = None;
        for word in words {
            let there = self.found(*word)?.word;
            let (mut was, mut is) = (self.old.spots(*word), self.new.spots(there));
            loop {
                let (was, is) = match (was.next(), is.next()) {
                    (Some(was), Some(is)) => (was, is),
                    (None, None) => break,
                    _ => return None,
                };
                let motion = *all.get_or_insert_with(|| Motion::between((was, is)));
                let corners = |quad: &Quad| [quad.ul, quad.ur, quad.ll, quad.lr];
                let mut corners = corners(was.quad).into_iter().zip(corners(is.quad));
                let alike = corners.all(|(was, is)| {
                    let (x, y) = motion.of(was);
                    (x - is.0).abs() <= ALIKE && (y - is.1).abs() <= ALIKE
                });
                if !alike || is.line.page != motion.page {
                    return None;
                }
            }
        }
        all
    }

    /// What becomes of what is drawn in `rect` on page `page` and is over no text: it goes
    /// with the nearest word there is of the block that it is by. Where there are not more than
    /// half of the block's, that is what is there in its place, and where there are none it is
    /// what others are in their place, on a page that something else is known of.
    pub(crate) fn by(&self, page: u32, rect: Sides) -> Result<By, Spent> {
        if self.bare[0].binary_search(&page).is_ok() {
            let motion = self
                .bare_page(page)
                .map(|page| Motion::onto(page, (0.0, 0.0)));
            return Ok(motion.map_or(By::NoText, By::With));
        }
        let standing = self.old.flow(Flow::Aside);
        let block = |word: usize| self.old.words.get(word).map(|word| word.block);
        // What is by a line that runs through no text, and is there no more, is by the text.
        for is_of_text in [false, true] {
            let near = self.nearest(page, rect, |word| {
                !(is_of_text && standing.contains(&word)) && !self.running.contains(&word)
            })?;
            let Some((word, _)) = near else {
                break;
            };
            let on = self.on.get(&page).map_or(&[][..], Vec::as_slice);
            self.look(on.len())?;
            let of_it = on.iter().filter(|other| block(**other) == block(word));
            let of_it: Words = of_it.map(|word| (*word, WHOLE)).collect();
            let near = self.nearest(page, rect, |other| {
                of_it.contains_key(&other) && self.found(other).is_some()
            })?;
            let motion = near.map(|near| self.beside(rect, near)).transpose()?;
            if let Some(motion) = motion.flatten() {
                let found = of_it.keys().filter(|word| self.found(**word).is_some());
                let is_there = 2 * found.count() > of_it.len();
                return Ok(if is_there {
                    By::With(motion)
                } else {
                    By::Instead(motion)
                });
            }
            if self.pages.contains_key(&page) {
                if let Some(motion) = self.with(page, rect, &of_it, None)? {
                    return Ok(By::Instead(motion));
                }
            }
            if !standing.contains(&word) {
                break;
            }
        }
        Ok(By::Gone)
    }

    /// How what is drawn in `rect` on page `page` goes with the nearest of `words` that is on
    /// page `there` of the new version, or on any. Where the new version has none of them,
    /// with what it has in their place: the word as far into that as the nearest is into them.
    pub(crate) fn with(
        &self,
        page: u32,
        rect: Sides,
        words: &Words,
        there: Option<u32>,
    ) -> Result<Option<Motion>, Spent> {
        let is_there = |word: usize| there.is_none() || self.new.page(word) == there;
        let near = self.nearest(page, rect, |word| {
            words.contains_key(&word) && self.found(word).is_some_and(|found| is_there(found.word))
        })?;
        if let Some(near) = near {
            let there = self.found(near.0).map(|found| found.word);
            return Ok(there
                .and_then(|there| self.pair(near, there))
                .map(Motion::between));
        }
        let Some(near) = self.nearest(page, rect, |word| words.contains_key(&word))? else {
            return Ok(None);
        };
        let now = self.now(words)?;
        let now = now.words.keys().copied().filter(|word| is_there(*word));
        let now: Vec<usize> = now.collect();
        let before = words.range(..near.0).count();
        let there = before.saturating_mul(now.len()) / words.len().max(1);
        let pair = now.get(there).and_then(|there| self.pair(near, *there));
        Ok(pair.map(Motion::between))
    }

    /// How what is drawn in `rect` goes with the word `near`, by whose block it is and which it
    /// is not over: beside the block, it stays as far from its side as it was, and goes from
    /// line to line with the word.
    fn beside(&self, rect: Sides, near: (usize, usize)) -> Result<Option<Motion>, Spent> {
        let there = self.found(near.0).map(|found| found.word);
        let pair = there.and_then(|there| Some((there, self.pair(near, there)?)));
        let Some((there, (was, is))) = pair else {
            return Ok(None);
        };
        let mut motion = Motion::between((was, is));
        let (was, is) = (was.line, is.line);
        let sides = self.sides(&self.old, near.0, was)?;
        let now = self.sides(&self.new, there, is)?;
        let (Some((left, right, height)), Some((new_left, new_right, _))) = (sides, now) else {
            return Ok(Some(motion));
        };
        let (from, to) = was.extent(&upright(rect));
        let middle = (from + to) / 2.0;
        let sides = if middle < left - AT_ITS_END * height {
            Some((left, new_left))
        } else if middle > right + AT_ITS_END * height {
            Some((right, new_right))
        } else {
            None
        };
        if let Some((side, now)) = sides {
            motion.from = was.point(side, was.across(motion.from));
            motion.to = is.point(now, is.across(motion.to));
        }
        Ok(Some(motion))
    }

    /// From where to where along `line`, which the word `at` of `reading` is on, its block is
    /// on that page, and how high the word is.
    fn sides(
        &self,
        reading: &Reading,
        at: usize,
        line: &Line,
    ) -> Result<Option<(f64, f64, f64)>, Spent> {
        let Some(block) = reading.words.get(at).map(|word| word.block) else {
            return Ok(None);
        };
        let of_it = |at: &usize| {
            reading
                .words
                .get(*at)
                .is_some_and(|word| word.block == block)
        };
        let before = (0..at).rev().take_while(of_it);
        let words = before.chain((at..reading.words.len()).take_while(of_it));
        let (mut count, mut from, mut to) = (0usize, f64::INFINITY, f64::NEG_INFINITY);
        for word in words {
            count += 1;
            for spot in reading
                .spots(word)
                .filter(|spot| spot.line.page == line.page)
            {
                let along = line.extent(spot.quad);
                (from, to) = (from.min(along.0), to.max(along.1));
            }
        }
        self.look(count)?;
        let height = reading.spots(at).find(|spot| spot.line.page == line.page);
        let height = height.map_or(0.0, |spot| {
            let (low, high) = line.extent_across(spot.quad);
            high - low
        });
        Ok((from < to).then_some((from, to, height)))
    }

    /// The piece `near` of a word of the old version, and what of the word `there` of the new
    /// one it is now: the piece as far into that, or its last, on the page that it begins on.
    fn pair(&self, near: (usize, usize), there: usize) -> Option<(Spot<'_>, Spot<'_>)> {
        let was = self.old.spots(near.0).nth(near.1)?;
        let page = self.new.page(there)?;
        let mut on_page = self.new.spots(there).filter(|spot| spot.line.page == page);
        let first = on_page.next()?;
        let further = on_page.take(near.1).last();
        Some((was, further.unwrap_or(first)))
    }

    /// Of the words of page `page` that `fits` holds of, the nearest to `rect`, with which of
    /// its pieces is; of those as near, the nearest to the middle of it.
    fn nearest(
        &self,
        page: u32,
        rect: Sides,
        fits: impl Fn(usize) -> bool,
    ) -> Result<Option<(usize, usize)>, Spent> {
        let on = self.on.get(&page).map_or(&[][..], Vec::as_slice);
        self.look(on.len())?;
        let middle = ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0);
        let middle = (middle.0, middle.1, middle.0, middle.1);
        let mut nearest: Option<((f64, f64), (usize, usize))> = None;
        for word in on.iter().copied().filter(|word| fits(*word)) {
            for (at, spot) in self.old.spots(word).enumerate() {
                let away = (apart(rect, spot.quad), apart(middle, spot.quad));
                if spot.line.page == page && nearest.is_none_or(|(least, _)| away < least) {
                    nearest = Some((away, (word, at)));
                }
            }
        }
        Ok(nearest.map(|(_, near)| near))
    }

    /// The page of the new version that is page `page` of the old one, which has no text: the
    /// one with as many without any before it, from the last page before it whose text both
    /// have on, where the two have as many of them up to the next one that is such.
    fn bare_page(&self, page: u32) -> Option<u32> {
        let before = self.pages.range(..page).next_back();
        let after = self.pages.range(page..).next();
        let [olds, news] = &self.bare;
        let from = before.map_or(0, |(page, _)| *page);
        let olds = between(olds, from, after.map_or(u32::MAX, |(page, _)| *page));
        let from = before.map_or(0, |(_, (_, last))| *last);
        let news = between(news, from, after.map_or(u32::MAX, |(_, (first, _))| *first));
        let place = olds.iter().position(|other| *other == page)?;
        news.get(place)
            .filter(|_| olds.len() == news.len())
            .copied()
    }

    fn found(&self, word: usize) -> Option<Found> {
        self.to.get(word).copied().flatten()
    }

    /// Takes `count` of what is left to look at.
    fn look(&self, count: usize) -> Result<(), Spent> {
        let left = self.left.get().checked_sub(count).ok_or(Spent)?;
        self.left.set(left);
        Ok(())
    }
}

/// How much of a word is covered.
struct Covered {
    /// From where to where along the word.
    part: [f64; 2],
    area: f64,
    /// Whether what covers it is over the word, or only touches it.
    is_over: bool,
}

/// The pages of `reading` that something of the text or of the notes is on.
fn pages_of_text(reading: &Reading) -> BTreeSet<u32> {
    let text = [Flow::Body, Flow::Notes].map(|flow| reading.flow(flow));
    let words = text.into_iter().flatten();
    let pages = words.flat_map(|word| reading.spots(word).map(|spot| spot.line.page));
    crate::sort::set(pages)
}

/// Those of `pages`, which are in order, from `from` to before `to`.
fn between(pages: &[u32], from: u32, to: u32) -> &[u32] {
    let from = pages.partition_point(|page| *page < from);
    let to = pages.partition_point(|page| *page < to);
    pages.get(from..to).unwrap_or_default()
}

/// What `keys` has the most of; of those it has as many of, the least.
fn most<K: Ord>(keys: impl Iterator<Item = K>) -> Option<K> {
    let mut counts: BTreeMap<K, usize> = BTreeMap::new();
    for key in keys {
        *counts.entry(key).or_default() += 1;
    }
    let mut most: Option<(K, usize)> = None;
    for (key, count) in counts {
        if most.as_ref().is_none_or(|(_, more)| count > *more) {
            most = Some((key, count));
        }
    }
    most.map(|(key, _)| key)
}

/// The rectangle round what of `words` of `reading` is on page `page`.
fn bounds(reading: &Reading, words: impl Iterator<Item = usize>, page: u32) -> Option<Sides> {
    let spots = words.flat_map(|word| reading.spots(word));
    let spots = spots.filter(|spot| spot.line.page == page);
    let bounds = spots.map(|spot| spot.quad.bounds());
    bounds.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// Whether a text markup over `quad` shows.
fn has_area(quad: &Quad) -> bool {
    let (dx, dy) = (quad.lr.0 - quad.ll.0, quad.lr.1 - quad.ll.1);
    let (ex, ey) = (quad.ul.0 - quad.ll.0, quad.ul.1 - quad.ll.1);
    quad.is_finite() && (dx * ey - dy * ex).abs() > 0.0
}

/// `rect` as a quadrilateral.
pub(crate) fn upright((x0, y0, x1, y1): Sides) -> Quad {
    Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    }
}

/// How far `quad` is from `rect`, squared: nothing where they touch.
fn apart(rect: Sides, quad: &Quad) -> f64 {
    let (x0, y0, x1, y1) = quad.bounds();
    let across = (x0 - rect.2).max(rect.0 - x1).max(0.0);
    let up = (y0 - rect.3).max(rect.1 - y1).max(0.0);
    across * across + up * up
}

/// By how many quarter turns, counter-clockwise, `is` runs another way than `was`, as near as
/// that comes. A line written down the page and one along it are two ways of writing, and
/// neither is the other turned.
fn quarters(was: &Line, is: &Line) -> u8 {
    if was.vertical != is.vertical {
        return 0;
    }
    let (from, to) = (was.along, is.along);
    let with = from.0 * to.0 + from.1 * to.1;
    let across = from.0 * to.1 - from.1 * to.0;
    if with.abs() >= across.abs() {
        if with < 0.0 {
            2
        } else {
            0
        }
    } else if across > 0.0 {
        1
    } else {
        3
    }
}
