//! A paragraph and the text that takes the place of its own: which words of that it says
//! already, how its lines stand as they read, and the level each character has in the one
//! text and the other (`docs/design/text-editing.md`, "What an edit changes").

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_shape::bidi::{self, BaseDirection, Level};
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use super::blocks::{ended_early, space_after};
use super::edges::{both, Frame};
use super::paragraph::Found;
use super::setting::SOFT_HYPHEN;
use super::stretch::{turns, Unit};
use super::words::{as_one, compared, is_end, is_space, Was, Word};
use super::{ObjectId, ObjectKind, PageObjects, Paragraph};
use crate::WritingMode;

/// A line of a paragraph as it is, measured as it reads: back from the right, where it
/// reads from there.
#[derive(Clone, Debug)]
pub(super) struct Line {
    /// Where it begins, and where it ends, the white space at the end not counted.
    pub(super) from: f64,
    pub(super) to: f64,
    /// Where the first of it to be seen stands.
    pub(super) ink: f64,
    /// The first and the last of its units there is something to see of.
    pub(super) shows: Option<(usize, usize)>,
    pub(super) order: Order,
    /// The unit that is the hyphen a word is parted by at its end.
    pub(super) hyphen: Option<usize>,
    /// Which of the paragraph's characters the first of it is.
    pub(super) begins: Option<usize>,
    /// Whether it ended though it had room for the first word of the next.
    pub(super) is_ended: bool,
    /// How far from its end that word would stand on it.
    pub(super) apart: f64,
    /// Whether all of it stands at one level.
    pub(super) is_even: bool,
}

/// How the units of a line stand along it.
#[derive(Clone, Debug)]
pub(super) struct Order {
    /// The place of each among them, and the one at each place.
    ranks: Vec<usize>,
    units: Vec<usize>,
    /// The places of those that glyphs show.
    shown: Vec<usize>,
}

impl Order {
    /// That of `units`, on a line that reads from right to left or not. Those no glyph
    /// shows stand between the two beside them that one does as those two read.
    fn of(units: &[Unit], rtl: bool) -> Order {
        let mut along: Vec<usize> = (0..units.len()).collect();
        crate::sort::by_key(&mut along, |at| {
            let unit = units.get(*at);
            unit.map(|unit| (unit.glyphs.start, unit.glyphs.end))
        });
        let is_shown = |at: &usize| {
            let unit = units.get(*at);
            unit.is_some_and(|unit| !unit.glyphs.is_empty())
        };
        let mut order: Vec<usize> = Vec::with_capacity(units.len());
        let mut unshown: Vec<usize> = Vec::new();
        for at in along.into_iter().map(Some).chain([None]) {
            if let Some(at) = at.filter(|at| !is_shown(at)) {
                unshown.push(at);
                continue;
            }
            let before = order.last().or(unshown.first());
            let after = at.as_ref().or(unshown.last());
            if before > after {
                unshown.reverse();
            }
            order.append(&mut unshown);
            order.extend(at);
        }
        if rtl {
            order.reverse();
        }
        let mut ranks = vec![0; units.len()];
        let mut shown = Vec::new();
        for (rank, at) in order.iter().enumerate() {
            if let Some(own) = ranks.get_mut(*at) {
                *own = rank;
            }
            if is_shown(at) {
                shown.push(rank);
            }
        }
        Order {
            ranks,
            units: order,
            shown,
        }
    }

    pub(super) fn rank(&self, unit: usize) -> Option<usize> {
        self.ranks.get(unit).copied()
    }

    pub(super) fn unit(&self, rank: usize) -> Option<usize> {
        self.units.get(rank).copied()
    }

    /// The nearest units on either side of the one at the place `rank`, which no glyph shows,
    /// that some do.
    fn beside(&self, rank: usize) -> [Option<usize>; 2] {
        let after = self.shown.partition_point(|shown| *shown < rank);
        let before = after.checked_sub(1).and_then(|at| self.shown.get(at));
        [before, self.shown.get(after)].map(|rank| self.unit(*rank?))
    }
}

/// The level each character of a text stands at, by where it begins.
pub(super) struct Levels {
    begins: Vec<usize>,
    levels: Vec<Level>,
}

impl Levels {
    pub(super) fn of(paragraph: &bidi::Paragraph) -> Levels {
        let own = paragraph.levels().iter().enumerate();
        let own = own.map(|(at, level)| (!paragraph.is_removed(at)).then_some(*level));
        let own: Vec<Option<Level>> = own.collect();
        // What UAX #9 gives none goes with what comes before it, and before anything has
        // one with what does first.
        let mut last = own.iter().find_map(|level| *level);
        let levels = own.into_iter().map(|level| {
            last = level.or(last);
            last.unwrap_or(paragraph.base_level())
        });
        let begins = paragraph.offsets().iter();
        let begins = begins.map(|at| usize::try_from(*at).unwrap_or(usize::MAX));
        Levels {
            levels: levels.collect(),
            begins: begins.collect(),
        }
    }

    /// Which character the byte `at` is of.
    pub(super) fn place(&self, at: usize) -> usize {
        let after = self.begins.partition_point(|begin| *begin <= at);
        after.saturating_sub(1)
    }

    /// How many characters begin before the byte `end`.
    pub(super) fn before(&self, end: usize) -> usize {
        self.begins.partition_point(|begin| *begin < end)
    }

    pub(super) fn at(&self, at: usize) -> Level {
        let level = self.levels.get(self.place(at)).copied();
        level.unwrap_or(Level::LTR)
    }
}

/// From where to where `ends` are as a line reads, which goes from right to left or not.
fn read((from, to): (f64, f64), rtl: bool) -> (f64, f64) {
    match rtl {
        true => (-to, -from),
        false => (from, to),
    }
}

/// Where the unit at `at` of a line of `found` stands as it reads, from right to left or
/// not: a space with no glyph between the two beside it that have some.
fn room(found: &Found, rtl: bool, order: &Order, (line, at): (usize, usize)) -> Option<(f64, f64)> {
    let (stretch, unit) = found.unit((line, at))?;
    let glyphs = stretch.glyphs.get(unit.glyphs.clone())?;
    if glyphs.is_empty() {
        let stands = |at: Option<usize>| {
            let (stretch, unit) = found.unit((line, at?))?;
            Some(read(stretch.room(unit), rtl))
        };
        let [before, after] = order.beside(order.rank(at)?).map(stands);
        let from = before.or(after.map(|(from, _)| (from, from)))?.1;
        let to = after.map_or(from, |(after, _)| after);
        return Some((from, to));
    }
    let own = stretch.room(unit);
    let own = match own.0 <= own.1 {
        true => own,
        // Nothing but what is drawn over a letter.
        false => glyphs
            .iter()
            .map(|glyph| (glyph.from.min(glyph.to), glyph.from.max(glyph.to)))
            .reduce(both)?,
    };
    Some(read(own, rtl))
}

/// The lines of `found`, which reads as `text`, measured for one that goes from right to
/// left or not.
fn lines(found: &Found, text: &str, rtl: bool) -> Vec<Line> {
    let frame = &found.frame;
    let characters = &found.characters;
    let says = |place: usize| {
        let (byte, _) = characters.get(place)?;
        text.get(*byte..)?.chars().next()
    };
    let at = |place: usize| Some((says(place)?, characters.get(place)?.1?));
    // Where the first character of each line is.
    let mut begins: BTreeMap<usize, usize> = BTreeMap::new();
    for (place, (_, of)) in characters.iter().enumerate() {
        if let Some((line, _)) = of {
            begins.entry(*line).or_insert(place);
        }
    }
    let shown = found.lines.iter().zip(&frame.lines).enumerate();
    let lines = shown.map(|(line, ((_, reading), edges))| {
        let units = &reading.units;
        let order = Order::of(units, rtl);
        let first = units.iter().position(|unit| !unit.is_blank());
        let shows = first.zip(units.iter().rposition(|unit| !unit.is_blank()));
        let (from, to) = edges.read(rtl);
        let inked = units
            .iter()
            .enumerate()
            .filter(|(_, unit)| !unit.is_blank());
        let inked = inked.filter_map(|(at, _)| room(found, rtl, &order, (line, at)));
        let ink = inked.reduce(both).map_or(from, |(from, _)| from);

        // What it ended in, and whether it had to end.
        let begin = begins.get(&(line + 1)).copied();
        let before = begin.and_then(|begin| begin.checked_sub(1));
        let last = before.and_then(at);
        let last = last.filter(|(_, (on, _))| *on == line);
        let hyphen = last.and_then(|(c, (_, unit))| (c == SOFT_HYPHEN).then_some(unit));
        let next = found.lines.get(line + 1);
        let had_room = next.is_some_and(|(stretch, reading)| {
            ended_early(edges, frame.left(edges), stretch, reading)
        });
        let is_ended = hyphen.is_none() && (had_room || last.is_some_and(|(c, _)| is_end(c)));
        let parted = before.and_then(says).is_some_and(char::is_whitespace);
        let apart = next.filter(|_| parted);
        Line {
            from,
            to,
            ink,
            shows,
            order,
            hyphen,
            begins: begins.get(&line).copied(),
            is_ended: is_ended && next.is_some(),
            apart: apart.map_or(0.0, |(next, _)| space_after(edges, next.baseline.tall)),
            is_even: true,
        }
    });
    lines.collect()
}

/// Has each letter of `words`, of `text`, that would be set as white space of `paragraph`
/// is, which is often of a font of its own, be set as a letter beside that white space: the
/// one before it, or the one after it where that alone looks as the white space does.
fn set_as_letters(
    page: &PageObjects,
    paragraph: &Paragraph,
    found: &Found,
    text: &str,
    words: &mut [Word],
) {
    let was = &*paragraph.text;
    let looks = |at: usize| {
        let run = found.styled_by(at)?.run;
        let object = page.object(&ObjectId::within(&found.path, run))?;
        let ObjectKind::Text(run) = &object.kind else {
            return None;
        };
        Some((&run.font, run.size, &object.fill))
    };
    let beside = |space: usize| {
        let (before, after) = was.split_at_checked(space)?;
        let is_letter = |(_, c): &(usize, char)| !c.is_whitespace();
        let before = before.char_indices().rev().find(is_letter);
        let before = before.map(|(at, _)| at);
        let after = after.char_indices().find(is_letter);
        let after = after.map(|(at, _)| space + at);
        let is_like = |at: usize| looks(at) == looks(space);
        let like = after.filter(|at| is_like(*at) && !before.is_some_and(is_like));
        like.or(before).or(after)
    };
    let blank = |at: usize| {
        let c = was.get(at..).and_then(|from| from.chars().next());
        c.is_some_and(char::is_whitespace)
    };
    // The white space last asked for, and the letter beside it: words put in one after
    // another are all put after the same.
    let mut last: Option<(usize, usize)> = None;
    for word in words {
        let Was::Other(styles) = &mut word.was else {
            continue;
        };
        let says = text.get(word.of.clone()).unwrap_or_default();
        let letters = says.chars().zip(styles);
        for (_, style) in letters.filter(|(c, at)| !c.is_whitespace() && blank(**at)) {
            let known = last.filter(|(space, _)| space == style);
            let (_, letter) = known.unwrap_or_else(|| (*style, beside(*style).unwrap_or(*style)));
            last = Some((*style, letter));
            *style = letter;
        }
    }
}

/// The levels of `text`, of a paragraph that goes from right to left or not: another
/// begins (UAX #9, P1) at each of `begins`, after a line that ended there by itself, and
/// after each character that ends a line and parts two paragraphs.
fn levels(rtl: bool, text: &str, begins: impl Iterator<Item = usize>) -> bidi::Paragraph {
    let base = if rtl { Level::RTL } else { Level::LTR };
    let parts = |c: char| is_end(c) && bidi_class(c) == BidiClass::B;
    let ends = text.char_indices().filter(|(_, c)| parts(*c));
    let ends = ends.map(|(at, c)| at + c.len_utf8());
    let mut begins: Vec<usize> = ends.chain(begins).collect();
    crate::sort::ascending(&mut begins);
    bidi::Paragraph::several(&as_one(text), base, &begins)
}

/// Whether `text` goes from right to left in the place of what `paragraph`, which was read
/// from `found`, says, the words `same` of that being in it still: never where nothing in
/// it is ever drawn from the right; as the elements over the paragraph say; as that went
/// where at least half of the letters that go so are there still; and else, another text
/// having taken its place, as more of its own do.
fn goes_from_the_right(
    page: &PageObjects,
    paragraph: &Paragraph,
    found: &Found,
    text: &str,
    same: &[(Range<usize>, usize)],
) -> bool {
    if paragraph.wmode == WritingMode::Vertical || !text.chars().any(turns) {
        return false;
    }
    if let Some(declared) = found.declared(page) {
        return declared == BaseDirection::RightToLeft;
    }
    // How many letters of a text go from the left, and how many from the right.
    let letters = |text: &str| {
        let mut goes = [0usize; 2];
        for c in text.chars() {
            match bidi_class(c) {
                BidiClass::L => goes[0] += 1,
                BidiClass::R | BidiClass::AL => goes[1] += 1,
                _ => {}
            }
        }
        goes
    };
    let own = |[left, right]: [usize; 2]| if paragraph.rtl { right } else { left };
    let stays = same.iter().map(|(was, _)| {
        let says = paragraph.text.get(was.clone());
        own(letters(says.unwrap_or_default()))
    });
    let (was, stays) = (own(letters(&paragraph.text)), stays.sum::<usize>());
    let [left, right] = letters(text);
    match was > 0 && 2 * stays >= was || left == right {
        true => paragraph.rtl,
        false => right > left,
    }
}

/// A paragraph and the text that takes the place of its own.
pub(super) struct Compared<'s, 't> {
    pub(super) paragraph: &'s Paragraph,
    pub(super) found: &'s Found,
    pub(super) text: &'t str,
    /// How the paragraph is set, as the text goes that takes the place of its own.
    pub(super) frame: Frame,
    pub(super) words: Vec<Word>,
    /// Those that are the same, each by where it was.
    same: Vec<(Range<usize>, usize)>,
    pub(super) lines: Vec<Line>,
    /// The words a line ended after though it had room for more, and which line that was.
    pub(super) ended: BTreeMap<usize, usize>,
    /// The levels of what the paragraph said.
    pub(super) was: Levels,
}

impl<'s, 't> Compared<'s, 't> {
    /// `text` in the place of `paragraph`, which was read from `found` on `page`.
    pub(super) fn of(
        page: &PageObjects,
        paragraph: &'s Paragraph,
        found: &'s Found,
        text: &'t str,
    ) -> Compared<'s, 't> {
        let mut words = compared(&paragraph.text, text, |at| found.goes_on(at));
        set_as_letters(page, paragraph, found, text, &mut words);
        let same = words.iter().enumerate();
        let same = same.filter_map(|(at, word)| match word.was {
            Was::Same(was) => Some((was..was + word.of.len(), at)),
            Was::Other(_) => None,
        });
        let same: Vec<(Range<usize>, usize)> = same.collect();
        let frame = Frame {
            rtl: goes_from_the_right(page, paragraph, found, text, &same),
            ..found.frame.clone()
        };
        let mut lines = lines(found, &paragraph.text, frame.rtl);

        let characters = &found.characters;
        let next = lines.windows(2).filter_map(|pair| match pair {
            [above, next] => next.begins.filter(|_| above.is_ended),
            _ => None,
        });
        let next = next.filter_map(|begins| Some(characters.get(begins)?.0));
        let next: Vec<usize> = next.collect();
        let was = levels(paragraph.rtl, &paragraph.text, next.into_iter());
        let was = Levels::of(&was);
        for (at, line) in lines.iter_mut().enumerate() {
            let own = line.begins.and_then(|begins| characters.get(begins..));
            let own = own.unwrap_or_default().iter();
            let own = own.take_while(|(_, of)| of.is_some_and(|(on, _)| on == at));
            let mut own = own.map(|(byte, _)| was.at(*byte));
            let level = own.next();
            line.is_even = own.all(|other| Some(other) == level);
        }
        let mut out = Compared {
            paragraph,
            found,
            text,
            frame,
            words,
            same,
            lines,
            ended: BTreeMap::new(),
            was,
        };
        out.ended = out.ends();
        out
    }

    /// Which way the text goes in the place of the paragraph's: a line that ends by itself
    /// is the last of a paragraph to UAX #9, as it was.
    pub(super) fn goes(&self) -> bidi::Paragraph {
        let ended = self.ended.keys().filter_map(|word| self.words.get(*word));
        let begins = ended.map(|word| word.of.end);
        levels(self.frame.rtl, self.text, begins)
    }

    /// Where the unit at `at` of the paragraph stands, as the text that takes the place of
    /// its own is measured.
    pub(super) fn room(&self, at: (usize, usize)) -> Option<(f64, f64)> {
        room(self.found, self.frame.rtl, &self.lines.get(at.0)?.order, at)
    }

    /// Whether the word at `at` is white space.
    pub(super) fn is_blank(&self, at: usize) -> bool {
        let says = self
            .words
            .get(at)
            .and_then(|word| self.text.get(word.of.clone()));
        says.is_some_and(|says| says.chars().all(is_space))
    }

    /// Whether the word at `at` is one that ends a line, and new.
    pub(super) fn is_end(&self, at: usize) -> bool {
        let word = self.words.get(at);
        let new = word.filter(|word| matches!(word.was, Was::Other(_)));
        let says = new.and_then(|word| self.text.get(word.of.clone()));
        says.is_some_and(|says| says.chars().all(is_end))
    }

    /// The words that lines of the paragraph which had room for more ended after, where
    /// something says still which those are: what stands where the next line begins, the
    /// last word of the line, or the first of the next.
    fn ends(&self) -> BTreeMap<usize, usize> {
        let word_of = |byte: usize| Some(self.word_of(byte)?.1);
        // Of each line where the character before its first is, and the first and the last
        // of it to be seen.
        let mut before: BTreeMap<usize, Option<usize>> = BTreeMap::new();
        let mut inked: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        let mut last = None;
        for (byte, of) in &self.found.characters {
            if let Some((line, _)) = of {
                before.entry(*line).or_insert(last);
                let says = self.paragraph.text.get(*byte..);
                let says = says.and_then(|says| says.chars().next());
                if says.is_some_and(|c| !c.is_whitespace()) {
                    inked.entry(*line).or_insert((*byte, *byte)).1 = *byte;
                }
            }
            last = Some(*byte);
        }
        let mut out = BTreeMap::new();
        for (line, _) in self.lines.iter().enumerate().filter(|(_, l)| l.is_ended) {
            let before = before.get(&(line + 1)).copied().flatten();
            let last = inked.get(&line).map(|(_, last)| *last);
            let first = inked.get(&(line + 1)).map(|(first, _)| *first);
            let after = before.and_then(word_of);
            let after = after.or_else(|| last.and_then(word_of));
            let after = after.or_else(|| first.and_then(word_of)?.checked_sub(1));
            let Some(after) = after else {
                continue;
            };
            let next = (after + 1..).find(|at| !self.is_blank(*at) || self.is_end(*at));
            let next = next.unwrap_or(self.words.len());
            let ends_there = self.is_end(next) || (after..next).any(|at| self.is_end(at));
            if next < self.words.len() && !ends_there {
                out.insert(next - 1, line);
            }
        }
        out
    }

    /// The word that is the same the byte `byte` of what the paragraph said is of, and where
    /// that began.
    pub(super) fn word_of(&self, byte: usize) -> Option<(usize, usize)> {
        let after = self.same.partition_point(|(was, _)| was.start <= byte);
        let (was, word) = self.same.get(after.checked_sub(1)?)?;
        was.contains(&byte).then_some((was.start, *word))
    }

    /// The bytes of what the paragraph said that the word at `at` is, where it is the same.
    pub(super) fn same(&self, at: usize) -> Option<Range<usize>> {
        let word = self.words.get(at)?;
        match word.was {
            Was::Same(was) => Some(was..was + word.of.len()),
            Was::Other(_) => None,
        }
    }

    /// Whether some of the word at `at`, which is the same, has another level among `now`
    /// than it had.
    pub(super) fn is_turned(&self, at: usize, now: &Levels) -> bool {
        let word = self.words.get(at).zip(self.same(at));
        word.is_some_and(|(word, was)| {
            let says = self.text.get(word.of.clone()).unwrap_or_default();
            let mut places = says.char_indices().map(|(place, _)| place);
            places.any(|place| now.at(word.of.start + place) != self.was.at(was.start + place))
        })
    }

    /// The units that show what is the same of the paragraph.
    pub(super) fn stays(&self) -> BTreeSet<(usize, usize)> {
        let found = self.found;
        let stays = self.same.iter().map(|(was, _)| found.within(was.clone()));
        let stays = stays.flat_map(|places| found.characters.get(places).unwrap_or_default());
        crate::sort::set(stays.filter_map(|(_, of)| *of))
    }
}
