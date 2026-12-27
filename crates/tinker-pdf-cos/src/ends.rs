//! Where the data of a stream end whose length does not lead to its `endstream` (7.3.8.2).
//!
//! They end at the `endstream` that is its own, whatever stands in them. That is the first behind
//! them, but where another stream begins before it, in an object behind the end of this one: then it
//! is the other's, and this one has lost its own. It ends where its object does, at the `endobj` or
//! where the next object begins, whichever comes first.
//!
//! This is told by the bytes of the file alone, and is the same however they are had: in one buffer,
//! in segments, from a source or in a scan for the objects of a file whose tables are discarded.
//!
//! A look for any of these may go to the end of the file, and any number of streams may take one.
//! So what a look goes through is remembered for the others: [`Ends`] has the stretches of a file
//! that were looked through, and what stands at the end of each. A look is over where it comes to
//! one of them, and the looks for all the streams of a file go through it once between them, in
//! whatever order they come.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Mutex;

use crate::headers::Further;
use crate::lexer::{is_regular, is_whitespace};
use crate::limits;
use crate::repair::{find_from, header_before_obj};
use crate::source::{Bytes, Window};
use crate::store::MutexExt;

/// How many bytes a look has put together for it at first, where they are not in
/// one piece. It has twice as many as long as it finds nothing in them, so that
/// what is put together is no more than a few times what it goes through, however
/// near the next word is and however many of the bytes are at hand.
const FIRST: u64 = 64;

/// What a look is for: a word that something begins or ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    /// `stream`, which an `endstream` ends in, and which stands behind a dictionary where the data
    /// of a stream begin.
    Stream,
    /// `obj`, which an `endobj` ends in, and the header of an object, as the repair scanner finds
    /// one ([`header_before_obj`]).
    Object,
}

impl Word {
    const fn letters(self) -> &'static [u8] {
        match self {
            Word::Stream => b"stream",
            Word::Object => b"obj",
        }
    }

    const fn length(self) -> u64 {
        self.letters().len() as u64
    }

    /// What stands at the word that is behind the bytes `before`: how far before the word it
    /// begins, and whether it is an end. `is_whole` says that the word ends where its letters do.
    ///
    /// `None` where it takes more of the bytes before it to tell, of which `is_all` says that there
    /// are none.
    fn told_by(self, before: &[u8], is_all: bool, is_whole: bool) -> Option<Option<(u64, bool)>> {
        const END: &[u8] = b"end";
        if before.len() < END.len() && !is_all {
            return None;
        }
        if before.ends_with(END) {
            // An `endstream` is one whatever is behind it: producers leave no space there.
            let is_one = is_whole || self == Word::Stream;
            return Some(is_one.then_some((END.len() as u64, true)));
        }
        if !is_whole {
            return Some(None);
        }
        match self {
            Word::Stream => {
                let before = trimmed(before);
                let is_told = is_all || before.len() > 1;
                is_told.then(|| before.ends_with(b">>").then_some((0, false)))
            }
            Word::Object => {
                // What is before its two numbers and the white space between them.
                let is_other = |byte: &u8| !byte.is_ascii_digit() && !is_whitespace(*byte);
                let is_told = is_all || before.iter().rev().any(is_other);
                let header = is_told.then(|| header_before_obj(before, before.len()));
                header.map(|header| header.map(|(at, ..)| (before.len() as u64 - at, false)))
            }
        }
    }
}

/// What stands at a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct What {
    /// Where it begins, which may be before the word.
    from: u64,
    /// Whether it is the end of a stream or of an object, and not where one begins.
    is_end: bool,
}

/// How far a file was looked through from somewhere on: at no word that begins before `end`
/// stands anything. At the one that begins there does what was `found`, or else nobody has looked
/// on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    end: u64,
    found: Option<What>,
}

/// The stretches of a file that were looked through for one word, by where each begins. None of
/// them touches another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Stretches(BTreeMap<u64, Stretch>);

impl Stretches {
    /// What is known from `at` on: the stretch that it is in, or that ends there with something.
    fn from(&self, at: u64) -> Option<Stretch> {
        let (_, stretch) = self.0.range(..=at).next_back()?;
        let is_in_it = at < stretch.end || at == stretch.end && stretch.found.is_some();
        is_in_it.then_some(*stretch)
    }

    /// Where the first stretch behind `at` begins.
    fn next(&self, at: u64) -> Option<u64> {
        let (at, _) = self.0.range(at.checked_add(1)?..).next()?;
        Some(*at)
    }

    /// Adds what was looked through from `start` on, as one with every stretch that it touches.
    fn add(&mut self, start: u64, stretch: Stretch) {
        let (mut start, mut own) = (start, stretch);
        while let Some((&at, &known)) = self.0.range(..=own.end).next_back() {
            if known.end < start {
                break;
            }
            self.0.remove(&at);
            start = start.min(at);
            // Of two that end in one place, one may not have looked at what is there.
            own = match known.end.cmp(&own.end) {
                core::cmp::Ordering::Less => own,
                core::cmp::Ordering::Equal => Stretch {
                    found: own.found.or(known.found),
                    ..own
                },
                core::cmp::Ordering::Greater => known,
            };
        }
        self.0.insert(start, own);
    }
}

/// What the looks for the ends of a file's streams remember for one another.
#[derive(Debug, Default)]
pub(crate) struct Ends {
    streams: Stretches,
    objects: Stretches,
    /// The `endstream` that is a stream's own where others begin in its data, if there is one, by
    /// where the word stands that its data are behind ([`Within::left`]).
    left: BTreeMap<u64, Option<u64>>,
    /// Bytes of a file read from a source that are here, for they were when they were last asked
    /// for ([`Within::reaching`]).
    here: Range<u64>,
}

impl Ends {
    fn of(&mut self, word: Word) -> &mut Stretches {
        match word {
            Word::Stream => &mut self.streams,
            Word::Object => &mut self.objects,
        }
    }
}

/// What the data of a stream end at whose length does not say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Its own `endstream`, which stands there.
    Endstream(u64),
    /// The `endobj` there, for it has lost its `endstream`.
    Endobj(u64),
    /// Where the next object begins, or the end of the file, for it has lost both.
    Next(u64),
}

/// The bytes of a view as far as one look has them, for it to find an end in.
///
/// What they do not tell takes [`Further`] ones: nothing is said of a file by where the bytes end
/// that are at hand.
///
/// Nothing is locked while the bytes are read, which a source may take its time for: two looks at
/// one time may go through the same bytes, and both are remembered.
pub(crate) struct Within<'v> {
    view: &'v Bytes<'v>,
    ends: &'v Mutex<Ends>,
    /// Where they end.
    to: u64,
    /// How many of them were gone through.
    gone: u64,
}

impl<'v> Within<'v> {
    /// The bytes of `view` before `to`, which are all here.
    fn of(view: &'v Bytes<'v>, ends: &'v Mutex<Ends>, to: u64) -> Within<'v> {
        Within {
            view,
            ends,
            to,
            gone: 0,
        }
    }

    /// All the bytes of `view`, which are here.
    pub(crate) fn all(view: &'v Bytes<'v>, ends: &'v Mutex<Ends>) -> Within<'v> {
        Within::of(view, ends, view.len())
    }

    /// The bytes of `view` that a window of `want` bytes from `at` has ([`Bytes::window`]): those
    /// that are not here are fetched as the window would fetch them. `None` where they do not
    /// come, which the view has noted.
    pub(crate) fn reaching(
        view: &'v Bytes<'v>,
        ends: &'v Mutex<Ends>,
        at: u64,
        want: u64,
    ) -> Option<Within<'v>> {
        let to = view.reach(at, want);
        if matches!(view, Bytes::Streamed(..)) {
            let known = ends.lock_safe().here.clone();
            let touches = !known.is_empty() && known.start <= to && at <= known.end;
            let here = match touches {
                true => {
                    view.hold(at..known.start)?;
                    view.hold(known.end..to)?;
                    at.min(known.start)..to.max(known.end)
                }
                false => {
                    view.hold(at..to)?;
                    at..to
                }
            };
            let mut ends = ends.lock_safe();
            let length = |bytes: &Range<u64>| bytes.end.saturating_sub(bytes.start);
            if length(&here) > length(&ends.here) {
                ends.here = here;
            }
        }
        Some(Within::of(view, ends, to))
    }

    /// Whether they are the last of the file.
    pub(crate) fn reaches_the_end(&self) -> bool {
        self.to >= self.view.len()
    }

    /// How long the file is.
    pub(crate) fn len(&self) -> u64 {
        self.view.len()
    }

    /// How many bytes were gone through that nobody had gone through before.
    pub(crate) fn gone(&self) -> u64 {
        self.gone
    }

    /// Where the `endstream` ends that stands at `at`.
    ///
    /// 7.3.8.2 has an end of line before it; blanks are tolerated because producers pad. Nothing
    /// is looked for: it is there or it is not.
    pub(crate) fn closed_at(&self, at: u64) -> Result<Option<u64>, Further> {
        const WORD: &[u8] = b"endstream";
        if at > self.len() {
            return Ok(None);
        }
        let slack = limits::MAX_STREAM_EOL_SKIP as u64 + WORD.len() as u64;
        let all = at.saturating_add(slack).min(self.len());
        let until = all.min(self.to);
        let window = self.window(&(at..until.max(at)))?;
        let held = window.bytes();
        let held = held
            .get(window.place(at)..window.place(until))
            .unwrap_or_default();
        let blank = held.iter().take(limits::MAX_STREAM_EOL_SKIP);
        let blank = blank.take_while(|byte| is_whitespace(**byte)).count();
        let is_there = held.get(blank..).is_some_and(|held| held.starts_with(WORD));
        match is_there {
            true => Ok(Some(at + (blank + WORD.len()) as u64)),
            false if until < all => Err(Further),
            false => Ok(None),
        }
    }

    /// Where data that begin at `from` end before the word at `keyword`: one end of line before
    /// it belongs to the file syntax, not to the data (7.3.8.2).
    pub(crate) fn data_before(&self, from: u64, keyword: u64) -> Result<u64, Further> {
        let from = keyword.saturating_sub(2).max(from);
        let window = self.window(&(from..keyword))?;
        let held = window
            .bytes()
            .get(window.place(from)..window.place(keyword));
        let mut held = held.unwrap_or_default();
        for eol in [b"\n", b"\r"] {
            held = held.strip_suffix(eol).unwrap_or(held);
        }
        Ok(from + held.len() as u64)
    }

    /// Whether nothing stands from `from` to `to` but the white space that may stand before the end
    /// of a stream.
    pub(crate) fn is_blank(&self, from: u64, to: u64) -> Result<bool, Further> {
        if from > to || to - from > limits::MAX_STREAM_EOL_SKIP as u64 {
            return Ok(false);
        }
        let window = self.window(&(from..to))?;
        let held = window.bytes().get(window.place(from)..window.place(to));
        Ok(held
            .unwrap_or_default()
            .iter()
            .all(|byte| is_whitespace(*byte)))
    }

    /// What the data end at that begin at `start`, where no length says it.
    pub(crate) fn end_of(&mut self, start: u64) -> Result<End, Further> {
        let mut at = start;
        while let Some((word, what)) = self.next(Word::Stream, at, u64::MAX)? {
            if what.is_end {
                return Ok(End::Endstream(what.from));
            }
            // Another stream begins there, in these data or behind them.
            if self.is_a_file(start)? {
                match self.left(start, word)? {
                    Some(own) => return Ok(End::Endstream(own)),
                    None => break,
                }
            }
            if self.next(Word::Object, start, word)?.is_some() {
                break;
            }
            // In no object, so that it is no more than a word of these data.
            at = word + 1;
        }
        let object = self.next(Word::Object, start, u64::MAX)?;
        Ok(match object {
            Some((_, what)) if what.is_end => End::Endobj(what.from),
            Some((_, what)) => End::Next(what.from),
            None => End::Next(self.len().max(start)),
        })
    }

    /// Whether the data that begin at `start` are a PDF file of their own, or one of a form's data
    /// (12.7.7), which have objects and streams as the file has that they are in.
    fn is_a_file(&self, start: u64) -> Result<bool, Further> {
        let until = start.saturating_add(5).min(self.len());
        if until > self.to {
            return Err(Further);
        }
        let window = self.window(&(start..until))?;
        let held = window.bytes().get(window.place(start)..window.place(until));
        Ok(matches!(held, Some(b"%PDF-" | b"%FDF-")))
    }

    /// The `endstream` of the stream whose data begin at `start` and are a file, which those have
    /// that begin at `first` and behind it: each of them has the next one that none behind it has,
    /// and this has the first that they leave.
    fn left(&mut self, start: u64, first: u64) -> Result<Option<u64>, Further> {
        // The word that the data are behind, which white space may stand between.
        let back = start.saturating_sub(limits::MAX_STREAM_EOL_SKIP as u64 + 8);
        let window = self.window(&(back..start))?;
        let held = window.bytes().get(window.place(back)..window.place(start));
        let own = trimmed(held.unwrap_or_default()).strip_suffix(Word::Stream.letters());
        let Some(own) = own.map(|before| back + before.len() as u64) else {
            return Ok(None);
        };
        // One that the others do not know is a stream would be looked at by each of them.
        if self.next(Word::Stream, own, own + 1)?.is_none() {
            return Ok(None);
        }
        if let Some(known) = self.ends.lock_safe().left.get(&own) {
            return Ok(*known);
        }
        let mut open = vec![own];
        let mut at = first;
        while let Some((word, what)) = self.next(Word::Stream, at, u64::MAX)? {
            self.gone = self.gone.saturating_add(1);
            at = word + 1;
            if what.is_end {
                let of = open.pop().unwrap_or(own);
                self.ends.lock_safe().left.insert(of, Some(what.from));
                if open.is_empty() {
                    return Ok(Some(what.from));
                }
                continue;
            }
            let known = self.ends.lock_safe().left.get(&word).copied();
            match known {
                None => open.push(word),
                // It has that one, and what is behind it is for the others.
                Some(Some(its)) => at = its + 1,
                // It has none, for want of one behind it.
                Some(None) => break,
            }
        }
        let mut ends = self.ends.lock_safe();
        ends.left.extend(open.into_iter().map(|of| (of, None)));
        Ok(None)
    }

    /// The bytes `range` of the file, and whatever the window has around them.
    fn window(&self, range: &Range<u64>) -> Result<Window<'v>, Further> {
        let want = range.end.saturating_sub(range.start);
        self.view.window(range.start, want).ok_or(Further)
    }

    /// The first `word` from `from` on that something stands at which begins there or behind, if
    /// there is one before `until`: where the word stands, and what stands there.
    fn next(&mut self, word: Word, from: u64, until: u64) -> Result<Option<(u64, What)>, Further> {
        let mut at = from;
        let mut step = match self.view {
            Bytes::Whole(_) => u64::MAX,
            Bytes::Streamed(..) | Bytes::Segmented(_) => FIRST,
        };
        loop {
            let (known, next) = {
                let mut ends = self.ends.lock_safe();
                let stretches = ends.of(word);
                (stretches.from(at), stretches.next(at))
            };
            at = known.map_or(at, |known| known.end);
            if at >= until {
                return Ok(None);
            }
            match known.and_then(|known| known.found) {
                Some(what) if what.from >= from => return Ok(Some((at, what))),
                // It begins before.
                Some(_) => at += 1,
                None if at.saturating_add(word.length()) > self.len() => return Ok(None),
                None => {
                    let until = next.unwrap_or(u64::MAX).min(until);
                    self.look(word, at, until.min(at.saturating_add(step)))?;
                    step = step.saturating_mul(2);
                }
            }
        }
    }

    /// Looks for `word` from `at` on, where nobody has, up to `until`, and remembers what stands
    /// there.
    fn look(&mut self, word: Word, at: u64, until: u64) -> Result<(), Further> {
        // It takes the byte behind a word to tell what it is, if there is one.
        let told = self.to.saturating_add(u64::from(self.reaches_the_end()));
        let until = until.min(told.saturating_sub(word.length()));
        if until <= at {
            return Err(Further);
        }
        let past = until - 1 + word.length();
        let window = self.window(&(at..past.saturating_add(1).min(self.to)))?;
        let held = window.bytes();
        let looked = held.get(..window.place(past)).unwrap_or(held);
        let mut from = window.place(at);
        let mut found = None;
        while let Some(hit) = find_from(looked, word.letters(), from) {
            let behind = held.get(hit + word.letters().len()).copied();
            let here = window.abs(hit as u64);
            if let Some(what) = self.what(word, &window, here, behind)? {
                found = Some((here, what));
                break;
            }
            from = hit + 1;
        }
        let stretch = Stretch {
            end: found.map_or(until, |(here, _)| here),
            found: found.map(|(_, what)| what),
        };
        self.ends.lock_safe().of(word).add(at, stretch);
        self.gone = self.gone.saturating_add(stretch.end - at + word.length());
        Ok(())
    }

    /// What stands at the `word` at `at`, if anything does, with `behind` it where the file goes
    /// on. `window` has the word.
    fn what(
        &self,
        word: Word,
        window: &Window<'_>,
        at: u64,
        behind: Option<u8>,
    ) -> Result<Option<What>, Further> {
        let is_whole = !behind.is_some_and(is_regular);
        let before = window.bytes().get(..window.place(at)).unwrap_or_default();
        let mut told = word.told_by(before, window.abs(0) == 0, is_whole);
        let mut back = 16u64;
        loop {
            if let Some(what) = told {
                return Ok(what.map(|(long, is_end)| What {
                    from: at.saturating_sub(long),
                    is_end,
                }));
            }
            // The window begins too near to it.
            back = back.saturating_mul(2);
            let from = at.saturating_sub(back);
            let window = self.window(&(from..at))?;
            let before = window.bytes().get(window.place(from)..window.place(at));
            told = word.told_by(before.unwrap_or_default(), from == 0, is_whole);
        }
    }
}

/// `bytes` without the white space that they end in (7.2.2).
fn trimmed(bytes: &[u8]) -> &[u8] {
    let blank = bytes.iter().rev().take_while(|byte| is_whitespace(**byte));
    bytes.get(..bytes.len() - blank.count()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::count;
    use crate::source::{Backing, Missed, SliceSource};
    use crate::streams::{extent_in, resolve_extent, Extent};
    use crate::warn::{WarningKind, WarningSink};
    use crate::{CosDocument, ObjRef, Object, Work};

    /// The next of a row of numbers that is the same in every run (xorshift64*).
    fn next(state: &mut u64) -> usize {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize
    }

    /// What ends data, what is taken for it, and what is not.
    const PIECES: &[&[u8]] = &[
        b"stream\n",
        b">>stream\n",
        b">>\r\nstream\r\n",
        b">> stream\r",
        b"> >stream\n",
        b">>streams\n",
        b">>stream\n%PDF-",
        b">>stream\n%FDF-1.2\n",
        b"%PDF-",
        b"endstream",
        b"\nendstream",
        b"\r\nendstream ",
        b" endstreams",
        b"endstrea",
        b"ends",
        b"7 0 obj",
        b"\n7 0 obj\n",
        b" 12  3 obj ",
        b"7 0 objx",
        b"7 0 obj/",
        b"x7 0 obj",
        b"7 0%c\nobj ",
        b" 0 obj",
        b"obj",
        b"endobj",
        b"\nendobj\n",
        b"endobj7 0 obj",
        b"endobjects",
        b"4 ",
        b"7",
        b" ",
        b"\n",
        b"\r\n",
        b"%",
        b">",
        b"abc",
        b"\0\x80\xff",
    ];

    /// Bytes of `count` pieces, of which a few come again and again.
    fn made(state: &mut u64, count: usize) -> Vec<u8> {
        let kinds: Vec<&[u8]> = (0..2 + next(state) % 7)
            .map(|_| PIECES[next(state) % PIECES.len()])
            .collect();
        let mut out = Vec::new();
        for _ in 0..count {
            let piece = match next(state) % 5 {
                0 => PIECES[next(state) % PIECES.len()],
                _ => kinds[next(state) % kinds.len()],
            };
            out.extend_from_slice(piece);
        }
        out
    }

    /// Where data begin in `bytes`: behind each `stream` and its end of line, or behind the word
    /// itself where what follows does not go on with it.
    fn begins(bytes: &[u8]) -> Vec<u64> {
        let mut out = Vec::new();
        for at in 6..=bytes.len() {
            if !bytes[..at].ends_with(b"stream") || bytes[..at].ends_with(b"endstream") {
                continue;
            }
            match bytes[at..] {
                [b'\r', b'\n', ..] => out.push(at as u64 + 2),
                [b'\r' | b'\n', ..] => out.push(at as u64 + 1),
                [next, ..] if is_regular(next) => {}
                _ => out.push(at as u64),
            }
        }
        out
    }

    /// Where the data end that begin at `start` and are said to be `declared` bytes, and what is
    /// said of it: the rule by itself, for all the bytes of a file and with nothing remembered.
    fn by_the_rule(bytes: &[u8], start: u64, declared: Option<u64>) -> (Extent, Vec<WarningKind>) {
        let start = start as usize;
        let is_blank = |bytes: &[u8]| bytes.iter().all(|byte| is_whitespace(*byte));
        let ends_a_word = |at: usize| bytes.get(at).is_none_or(|byte| !is_regular(*byte));
        // Its length leads to the word, with nothing but some white space before that.
        let declared_end = declared.map(|declared| start.saturating_add(declared as usize));
        let stated = declared_end.filter(|end| *end <= bytes.len());
        if let Some(end) = stated {
            let blank = bytes[end..].iter().take(limits::MAX_STREAM_EOL_SKIP);
            let blank = blank.take_while(|byte| is_whitespace(**byte)).count();
            if bytes[end + blank..].starts_with(b"endstream") {
                let extent = Extent {
                    data: start as u64..end as u64,
                    closed: Some((end + blank + 9) as u64),
                };
                return (extent, Vec::new());
            }
        }
        let without_an_eol = |mut end: usize| {
            for eol in *b"\n\r" {
                end -= usize::from(end > start && bytes[end - 1] == eol);
            }
            end
        };

        // Every `endstream`, with every word behind a dictionary that another stream's data are
        // behind.
        let is_behind_one = |at: usize| trimmed(&bytes[..at]).ends_with(b">>");
        let mut words: Vec<(usize, bool)> = Vec::new();
        for at in start..bytes.len() {
            let rest = &bytes[at..];
            if rest.starts_with(b"endstream") {
                words.push((at, true));
            } else if rest.starts_with(b"stream") && ends_a_word(at + 6) && is_behind_one(at) {
                words.push((at, false));
            }
        }
        // The first place where an object ends or begins, and which of the two.
        let object = (start..bytes.len()).find_map(|at| {
            if !bytes[at..].starts_with(b"obj") || !ends_a_word(at + 3) {
                return None;
            }
            match bytes[..at].ends_with(b"end") {
                true => (at - 3 >= start).then_some((at, at - 3, true)),
                false => header_before_obj(bytes, at)
                    .filter(|(from, ..)| *from >= start as u64)
                    .map(|(from, ..)| (at, from as usize, false)),
            }
        });
        let is_a_file = |of: &[u8]| of.starts_with(b"%PDF-") || of.starts_with(b"%FDF-");
        let own_word = trimmed(&bytes[..start]).len() - 6;
        let own = match is_a_file(&bytes[start..]) {
            // The first that the streams in the file leave, where this is one as they are. One
            // that no stream begins before is this one's all the same.
            true => {
                let mut open = 1;
                let left = words.iter().find_map(|(at, is_end)| {
                    open += if *is_end { -1 } else { 1 };
                    (open == 0).then_some(*at)
                });
                let is_first = words.first().is_some_and(|(_, is_end)| *is_end);
                left.filter(|_| is_first || is_behind_one(own_word))
            }
            // The first, if no stream begins before it that an object does before.
            false => {
                let begins = |(at, is_end): &&(usize, bool)| {
                    !is_end && object.is_some_and(|(word, ..)| word < *at)
                };
                let other = words.iter().find(begins).map_or(bytes.len(), |(at, _)| *at);
                let own = words.iter().find(|(at, is_end)| *is_end && *at < other);
                own.map(|(at, _)| *at)
            }
        };
        if let Some(at) = own {
            let end = without_an_eol(at);
            let actual = (end - start) as u64;
            let extent = Extent {
                data: start as u64..end as u64,
                closed: Some((at + 9) as u64),
            };
            let recovered = WarningKind::StreamLengthRecovered { declared, actual };
            return (extent, vec![recovered]);
        }
        let (at, end) = match object {
            Some((_, at, true)) => (at, without_an_eol(at)),
            Some((_, at, false)) => (at, at),
            None => (bytes.len(), bytes.len()),
        };
        let leads_there = |stated: &usize| {
            *stated <= at
                && at - stated <= limits::MAX_STREAM_EOL_SKIP
                && is_blank(&bytes[*stated..at])
        };
        let extent = Extent {
            data: start as u64..stated.filter(leads_there).unwrap_or(end) as u64,
            closed: None,
        };
        (extent, vec![WarningKind::StreamEndstreamMissing])
    }

    fn kinds(sink: &WarningSink) -> Vec<WarningKind> {
        sink.warnings().iter().map(|warning| warning.kind).collect()
    }

    /// **Where a stream ends is told by the file, and not by how its bytes are had**, nor by what
    /// was looked at before: in a buffer, in segments and from a source, in windows of any length,
    /// which say that they do not tell it or say what all the bytes do.
    #[test]
    fn an_end_is_where_the_rule_has_it_however_the_bytes_are_had() {
        let mut state = 0x9e37_79b9_7f4a_7c15;
        let (mut own, mut lost, mut files, mut short) = (0u32, 0u32, 0u32, 0u32);
        for round in 0..3_000 {
            let count = 6 + next(&mut state) % 60;
            let bytes = made(&mut state, count);
            let len = bytes.len();
            let begins = begins(&bytes);
            if begins.is_empty() {
                continue;
            }
            let at = [next(&mut state) % len, next(&mut state) % len];
            let (first, second) = (at[0].min(at[1]), at[0].max(at[1]));
            let parts = [&bytes[..first], &bytes[first..second], &bytes[second..]];
            for backing in [
                Backing::whole_buffer(Arc::from(&bytes[..])),
                Backing::segments(parts.map(Arc::from).to_vec()),
                Backing::chunked(Arc::new(SliceSource::new(bytes.clone()))),
            ] {
                let missed = Missed::new();
                let view = backing.view(&missed);
                let ends = Mutex::new(Ends::default());
                for _ in 0..3 * begins.len() {
                    let start = begins[next(&mut state) % begins.len()];
                    let want = 1 + next(&mut state) as u64 % (2 * len as u64);
                    let declared = match next(&mut state) % 4 {
                        0 => None,
                        1 => Some(next(&mut state) as u64 % 9),
                        _ => Some(next(&mut state) as u64 % (len as u64 + 9)),
                    };
                    let expected = by_the_rule(&bytes, start, declared);
                    let told = String::from_utf8_lossy(&bytes);
                    let of = format!("{start}, {want}, {declared:?} of {told:?}");

                    let mut within = Within::reaching(&view, &ends, start, want).expect("here");
                    let mut sink = WarningSink::new();
                    match resolve_extent(&mut within, start, declared, None, &mut sink) {
                        Ok(extent) => assert_eq!((extent, kinds(&sink)), expected, "{of}"),
                        Err(Further) => {
                            assert!(!within.reaches_the_end() && sink.is_empty(), "{of}");
                            short += 1;
                        }
                    }
                    let ceiling = Some(next(&mut state) as u64 % (len as u64 + 9));
                    let ceiling = ceiling.filter(|_| next(&mut state) % 2 == 0);
                    let (stream, first) = ((start, declared), (want, ceiling));
                    let mut sink = WarningSink::new();
                    let extent = extent_in(&view, &ends, stream, None, first, &mut sink);
                    let found = (extent.expect("here"), kinds(&sink));
                    assert_eq!(found, expected, "{of}");
                    own += u32::from(found.0.closed.is_some());
                    lost += u32::from(found.0.closed.is_none());
                    files += u32::from(bytes[start as usize..].starts_with(b"%PDF-"));
                }
                assert!(missed.get().is_none(), "round {round}");
            }
        }
        let counts = (own, lost, files, short);
        assert!(
            own > 20_000 && lost > 20_000 && files > 2_000 && short > 5_000,
            "{counts:?}"
        );
    }

    /// **What was looked through is one stretch where it is together**: the stretches that looks
    /// add in any order are those of the bytes that were looked through, each up to the next of
    /// what is looked for, and no two of them touch.
    #[test]
    fn stretches_that_touch_are_one() {
        let mut state = 7;
        for _ in 0..2_000 {
            let len = 1 + next(&mut state) % 40;
            let hits: Vec<bool> = (0..len).map(|_| next(&mut state) % 6 == 0).collect();
            let mut stretches = Stretches::default();
            // What is known of each place: that it was looked at.
            let mut looked = vec![false; len];
            for _ in 0..next(&mut state) % 12 {
                let start = next(&mut state) % len;
                let until = start + 1 + next(&mut state) % (len - start);
                let hit = (start..until).find(|at| hits[*at]);
                let end = hit.unwrap_or(until);
                let what = |at: usize| What {
                    from: 100 + at as u64,
                    is_end: at % 2 == 0,
                };
                let stretch = Stretch {
                    end: end as u64,
                    found: hit.map(what),
                };
                stretches.add(start as u64, stretch);
                looked[start..hit.map_or(until, |at| at + 1)].fill(true);
                let mut expected = Stretches::default();
                let mut at = 0;
                while at < len {
                    if !looked[at] {
                        at += 1;
                        continue;
                    }
                    let begins = at;
                    while at < len && looked[at] && !hits[at] {
                        at += 1;
                    }
                    let found = (at < len && looked[at]).then(|| what(at));
                    let end = at as u64;
                    expected.0.insert(begins as u64, Stretch { end, found });
                    at += usize::from(found.is_some());
                }
                assert_eq!(stretches, expected);
            }
            for (at, looked) in looked.into_iter().enumerate() {
                let known = stretches.from(at as u64);
                assert_eq!(known.is_some(), looked, "{at} of {stretches:?}");
            }
        }
    }

    /// Objects from 3 on of which each is `body`, behind a catalog and an empty page tree, and
    /// `behind` them what else there is before the cross-reference. `header` is what stands
    /// between an object's generation and its `obj`.
    fn document(count: usize, header: &str, body: &str, behind: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (num, body) in ["<< /Type /Catalog /Pages 2 0 R >>\nendobj\n"]
            .into_iter()
            .chain(["<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n"])
            .chain((0..count).map(|_| body))
            .enumerate()
        {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0{header}obj {body}", num + 1).as_bytes());
        }
        out.extend_from_slice(behind.as_bytes());
        let (table, size) = (out.len(), offsets.len() + 1);
        let entries = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
        let end = format!(
            "xref\n0 {size}\n0000000000 65535 f \n{}trailer\n<< /Size {size} /Root 1 0 R >>\n\
             startxref\n{table}\n%%EOF\n",
            entries.collect::<String>()
        );
        out.extend_from_slice(end.as_bytes());
        out
    }

    /// **A look has no more put together than it goes through**, a few times: from a source and
    /// across the end of a segment, in a file that a stream holds with hundreds of streams of its
    /// own, for each of which it goes no further than the next word.
    #[test]
    fn a_look_puts_together_what_it_goes_through() {
        let copied = |count: usize, how: &str| {
            let own = "1 0 obj << /Length 2 >> stream\nab\nendstream endobj\n".repeat(count);
            let stream = format!("<< /Length 3 >> stream\n%PDF-1.7\n{own}\nendstream endobj\n");
            let bytes = document(1, " ", &stream, "");
            let doc = match how {
                "a source" => CosDocument::open_source(Arc::new(SliceSource::new(bytes.clone()))),
                _ => {
                    let (first, second) = bytes.split_at(bytes.len() - 400);
                    CosDocument::open_appended(first, second)
                }
            };
            let doc = doc.expect("it opens");
            let r = ObjRef::new(3, 0);
            let object = doc.get(r).expect("it reads");
            let stream = object.as_stream().expect("a stream");
            let _ = count::copies();
            let range = doc.stream_range(r, stream, &Missed::new(), &mut WarningSink::new());
            let range = range.expect("here");
            let copied = count::copies();
            assert_eq!(range.end - range.start, 9 + own.len() as u64, "{how}");
            assert!(
                copied < 12 * bytes.len() as u64,
                "{how}: {copied} of {}",
                bytes.len()
            );
            copied
        };
        for how in ["a source", "segments"] {
            let (small, large) = (copied(300, how), copied(1_200, how));
            assert!(
                small > 0 && 10 * large <= 44 * small,
                "{how}: {large} against {small}"
            );
        }
    }

    /// **Every stream ends where the rule has it, and the file is looked through once for all of
    /// them**: a few hundred streams that have lost their `endstream`, or whose lengths lie, read
    /// in their order, from the last to the first and in one that is neither, from a buffer, from
    /// segments, from a source, from a file whose tables are discarded and in a document that was
    /// reopened.
    #[test]
    fn streams_that_lost_their_end_are_looked_through_once() {
        const COUNT: usize = 400;
        let lost = |stated: &str| format!("<< {stated} >> stream\nabcdefgh\nendobj\n");
        let whole = "<< /Length 99 >> stream\nabcdefgh\nendstream endobj\n".to_string();
        let words = "<< /Length 3 >> stream\n7 0 obj endobj\nendstream endobj\n".to_string();
        let file = "<< /Length 3 >> stream\n%PDF-1.7\n1 0 obj << >> stream\nab\nendstream \
                    endobj\nendstream endobj\n";
        let cut = "<< /Length 3 >> stream\n%PDF-1.7\n1 0 obj << >> stream\nab\n";
        let long = "/Length 999999".to_string();
        let far = " ".repeat(9_000);
        for (name, header, body, behind) in [
            ("none in the file", " ", lost("/Length 3"), ""),
            ("no length", " ", lost(""), "\n"),
            ("a length that leads there", " ", lost("/Length 8"), ""),
            (
                "one behind them all",
                " ",
                lost("/Length 3"),
                " endstream\n",
            ),
            (
                "one far behind them",
                " ",
                lost(""),
                &format!("{far}endstream\n"),
            ),
            ("a length past the end", " ", lost(&long), ""),
            ("a length that lies", " ", whole, ""),
            ("data that look like objects", " ", words, ""),
            ("data that are a file", " ", file.to_string(), ""),
            ("a file that is cut", " ", cut.to_string(), ""),
            ("headers that no scan finds", "%\n", lost("/Length 3"), ""),
            ("neither for long", "%\n", lost(""), &far),
        ] {
            let bytes = document(COUNT, header, &body, behind);
            let (first, second) = bytes.split_at(bytes.len() / 3);
            let open = |how: &str| match how {
                "a buffer" => CosDocument::open(bytes.clone()).expect("it opens"),
                "segments" => CosDocument::open_appended(first, second).expect("it opens"),
                "a source" => {
                    let source = Arc::new(SliceSource::new(bytes.clone()));
                    CosDocument::open_source(source).expect("it opens")
                }
                _ => CosDocument::open(bytes.clone())
                    .expect("it opens")
                    .repaired()
                    .expect("it is repaired"),
            };
            for how in ["a buffer", "segments", "a source", "a repair"] {
                // The objects in a file that is cut are the document's, for all that a scan can
                // tell, and those that it finds no header of are in no index of its.
                if how == "a repair" && (header != " " || name == "a file that is cut") {
                    continue;
                }
                let numbers = 3..3 + COUNT as u32;
                let expected: Vec<_> = {
                    let doc = open(how);
                    let of = |num: u32| {
                        let object = doc.get(ObjRef::new(num, 0)).expect("it reads");
                        let Object::Stream(stream) = &*object else {
                            panic!("{name}, {how}: {num} is a stream");
                        };
                        by_the_rule(&bytes, stream.data_start, stream.len_hint)
                    };
                    numbers.clone().map(of).collect()
                };
                for order in 0..3 {
                    let doc = open(how);
                    let mut places: Vec<usize> = (0..COUNT).collect();
                    match order {
                        0 => {}
                        1 => places.reverse(),
                        _ => places.sort_by_key(|at| (at * 7) % 13),
                    }
                    let work = Work::new();
                    for at in places {
                        let r = ObjRef::new(numbers.start + at as u32, 0);
                        let object = doc.get(r).expect("it reads");
                        let stream = object.as_stream().expect("a stream");
                        let (missed, mut sink) = (Missed::new(), WarningSink::new());
                        let range = doc.stream_range(r, stream, &missed, &mut sink);
                        let expected = &expected[at].0.data;
                        assert_eq!(range.as_ref(), Some(expected), "{name}, {how}: {r}");
                        sink.steps().tally(&work);
                        doc.stream_decoded_counted(r, Some(&work))
                            .expect("it decodes");
                    }
                    let scanned = work.stats().bytes_scanned;
                    // Once for each of the two words, with the last bytes of each window again,
                    // which may be the first of a word. By itself each would go through half the
                    // file.
                    let most = 2 * bytes.len() as u64 + 60 * COUNT as u64;
                    assert!(scanned <= most, "{name}, {how}: {scanned} of {most}");
                    let mut said: Vec<_> = doc
                        .warnings()
                        .into_iter()
                        .filter(|warning| {
                            matches!(
                                warning.kind,
                                WarningKind::StreamLengthRecovered { .. }
                                    | WarningKind::StreamEndstreamMissing
                            )
                        })
                        .map(|warning| (warning.object.map(|object| object.num), warning.kind))
                        .collect();
                    said.sort_by_key(|(num, _)| *num);
                    let mut of_each = Vec::new();
                    for (num, (_, kinds)) in numbers.clone().zip(&expected) {
                        of_each.extend(kinds.iter().map(|kind| (Some(num), *kind)));
                    }
                    assert_eq!(said, of_each, "{name}, {how}");
                }
            }
        }
    }
}
