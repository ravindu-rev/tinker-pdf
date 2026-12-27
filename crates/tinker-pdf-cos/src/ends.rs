//! Where the data of a stream end whose length does not say so (7.3.8.2): at the next
//! `endstream` behind them, or where there is none, at the next object.
//!
//! A stream that has lost its `endstream` has the next one looked for to the end of the file, and
//! any number of streams may have lost theirs. So what a look goes through is remembered for the
//! others: [`Ends`] has the stretches of a file that were looked through, for each of the two
//! things that a look is for, and what stands at the end of each stretch. A look is over where it
//! comes to one of them, and the looks for all the streams of a file go through it once between
//! them, in whatever order they come.
//!
//! What a look finds is what one by itself finds in the bytes it has. Those are all of them,
//! where a file is in hand. Of one that is read from a source they are as many as a window has,
//! which is doubled until it tells ([`Within::reaching`]).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Mutex;

use crate::headers::Further;
use crate::lexer::{is_regular, is_whitespace};
use crate::limits;
use crate::repair::{find_from, header_before_obj};
use crate::source::{Bytes, Window};
use crate::store::MutexExt;
use crate::streams::{data_before, endstream_follows, Behind};

/// What a look is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    /// `endstream`, wherever it stands.
    Endstream,
    /// The `obj` that ends the header of an object, as the repair scanner finds one
    /// ([`header_before_obj`]).
    Object,
}

impl Word {
    const fn letters(self) -> &'static [u8] {
        match self {
            Word::Endstream => b"endstream",
            Word::Object => b"obj",
        }
    }

    const fn length(self) -> u64 {
        self.letters().len() as u64
    }
}

/// How far a file was looked through from somewhere on: none of what was looked for begins before
/// `end`. One does there where something was `found`, and else nobody has looked on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    end: u64,
    /// Where what begins that ends in the word at `end`: the word itself, or an object's header.
    found: Option<u64>,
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
    endstream: Stretches,
    object: Stretches,
    /// Where the header begins that ends where the bytes of a look did, if one does, by where
    /// that was ([`Within::cut_header`]).
    cut: BTreeMap<u64, Option<u64>>,
    /// Bytes of a file read from a source that are here, for they were when they were last asked
    /// for ([`Within::reaching`]).
    here: Range<u64>,
}

impl Ends {
    fn of(&mut self, word: Word) -> &mut Stretches {
        match word {
            Word::Endstream => &mut self.endstream,
            Word::Object => &mut self.object,
        }
    }
}

/// The bytes of a view as far as one look has them, for it to find an end in ([`Behind`]).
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
    pub(crate) fn of(view: &'v Bytes<'v>, ends: &'v Mutex<Ends>, to: u64) -> Within<'v> {
        Within {
            view,
            ends,
            to,
            gone: 0,
        }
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

    /// How many bytes were gone through that nobody had gone through before.
    pub(crate) fn gone(&self) -> u64 {
        self.gone
    }

    /// The bytes `range` of the file, and whatever the window has around them.
    fn window(&self, range: &Range<u64>) -> Result<Window<'v>, Further> {
        let want = range.end.saturating_sub(range.start);
        self.view.window(range.start, want).ok_or(Further)
    }

    /// How many bytes it takes to tell that `word` is there: its letters, and for the end of a
    /// header what comes behind it, if anything does.
    fn length(&self, word: Word) -> u64 {
        let is_told_behind = word == Word::Object && !self.reaches_the_end();
        word.length() + u64::from(is_told_behind)
    }

    /// The first `word` from `from` on that these bytes tell: where it stands, and where what it
    /// ends begins.
    fn next(&mut self, word: Word, from: u64) -> Result<Option<(u64, u64)>, Further> {
        let mut at = from;
        loop {
            let (known, next) = {
                let mut ends = self.ends.lock_safe();
                let stretches = ends.of(word);
                (stretches.from(at), stretches.next(at))
            };
            at = known.map_or(at, |known| known.end);
            if at.saturating_add(self.length(word)) > self.to {
                return Ok(None);
            }
            if let Some(found) = known.and_then(|known| known.found) {
                return Ok(Some((at, found)));
            }
            if let Some(found) = self.look(word, at, next)? {
                return Ok(Some(found));
            }
        }
    }

    /// Looks for `word` from `at` on, which nobody has, up to where the `next` stretch begins or
    /// these bytes end, and remembers what is there.
    fn look(
        &mut self,
        word: Word,
        at: u64,
        next: Option<u64>,
    ) -> Result<Option<(u64, u64)>, Further> {
        // One that begins before the next stretch may end in it.
        let until = next.map_or(self.to, |next| next.saturating_add(word.length()));
        let until = until.min(self.to);
        let window = self.window(&(at..until))?;
        let held = window.bytes();
        let held = held.get(..window.place(until)).unwrap_or(held);
        // The first of these bytes that does not tell whether the word begins there.
        let clear = (until + 1).saturating_sub(self.length(word));
        let clear = clear.min(next.unwrap_or(u64::MAX));
        let mut from = window.place(at);
        let mut found = None;
        while let Some(hit) = find_from(held, word.letters(), from) {
            let here = window.abs(hit as u64);
            if here >= clear {
                break;
            }
            let behind = held.get(hit + word.letters().len());
            let begins = match word {
                Word::Endstream => Some(here),
                Word::Object if behind.is_some_and(|byte| is_regular(*byte)) => None,
                Word::Object => self.header_before(&window, here)?,
            };
            if let Some(begins) = begins {
                found = Some((here, begins));
                break;
            }
            from = hit + 1;
        }
        let stretch = Stretch {
            end: found.map_or(clear, |(here, _)| here),
            found: found.map(|(_, begins)| begins),
        };
        self.ends.lock_safe().of(word).add(at, stretch);
        let gone = found.map_or(until, |(here, _)| here + word.length()) - at;
        self.gone = self.gone.saturating_add(gone);
        Ok(found)
    }

    /// Where the header begins that ends in the `obj` at `at`, if one does. `window` has that, and
    /// may begin within the header.
    fn header_before(&self, window: &Window<'_>, at: u64) -> Result<Option<u64>, Further> {
        // It is told by what there is before its numbers and the white space between them.
        let told = |window: &Window<'_>| {
            let place = window.place(at);
            let before = window.bytes().get(..place).unwrap_or_default();
            let is_other = |byte: &u8| !byte.is_ascii_digit() && !is_whitespace(*byte);
            let is_told = window.abs(0) == 0 || before.iter().rev().any(is_other);
            let header = header_before_obj(window.bytes(), place);
            is_told.then(|| header.map(|(begins, ..)| window.abs(begins)))
        };
        let mut told_here = told(window);
        // The word that stands before a stream's data is as long as this.
        let mut back = at.saturating_sub(window.abs(0)).saturating_add(8);
        loop {
            if let Some(header) = told_here {
                return Ok(header);
            }
            let from = at.saturating_sub(back);
            told_here = told(&self.window(&(from..at + Word::Object.length()))?);
            back = back.saturating_mul(2);
        }
    }

    /// Where the header begins that ends where these bytes do, if they are not the last and it
    /// begins from `from` on. An `obj` is the end of a header there whatever comes behind it,
    /// which these bytes do not tell.
    fn cut_header(&self, from: u64) -> Result<Option<u64>, Further> {
        let at = self.to.saturating_sub(Word::Object.length());
        if self.reaches_the_end() || at < from {
            return Ok(None);
        }
        let known = self.ends.lock_safe().cut.get(&self.to).copied();
        let begins = match known {
            Some(begins) => begins,
            None => {
                let window = self.window(&(at..self.to))?;
                let held = window.bytes().get(window.place(at)..window.place(self.to));
                let begins = match held == Some(Word::Object.letters()) {
                    true => self.header_before(&window, at)?,
                    false => None,
                };
                self.ends.lock_safe().cut.insert(self.to, begins);
                begins
            }
        };
        Ok(begins.filter(|begins| *begins >= from))
    }
}

impl Behind for Within<'_> {
    type Missing = Further;

    fn end(&self) -> u64 {
        self.to
    }

    fn is_followed(&mut self, at: u64) -> Result<bool, Further> {
        let slack = limits::MAX_STREAM_EOL_SKIP as u64 + Word::Endstream.length();
        let until = at.saturating_add(slack).min(self.to);
        let window = self.window(&(at..until))?;
        let held = window.bytes();
        let held = held.get(..window.place(until)).unwrap_or(held);
        Ok(endstream_follows(held, window.place(at) as u64))
    }

    fn endstream(&mut self, from: u64) -> Result<Option<u64>, Further> {
        let found = self.next(Word::Endstream, from)?;
        Ok(found.map(|(at, _)| at))
    }

    fn data_before(&mut self, from: u64, keyword: u64) -> Result<u64, Further> {
        let from = keyword.saturating_sub(2).max(from);
        let window = self.window(&(from..keyword))?;
        let (start, end) = (window.place(from), window.place(keyword));
        Ok(window.abs(data_before(window.bytes(), start, end) as u64))
    }

    fn header(&mut self, from: u64) -> Result<Option<u64>, Further> {
        let mut at = from;
        while let Some((word, begins)) = self.next(Word::Object, at)? {
            // One that begins before the data does is not behind them.
            if begins >= from {
                return Ok(Some(begins));
            }
            at = word + 1;
        }
        self.cut_header(from)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::repair::Searches;
    use crate::source::{Backing, Missed, SliceSource};
    use crate::streams::resolve_extent;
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
        b"stream\r\n",
        b"stream\r",
        b"stream(",
        b"endstream",
        b"\nendstream",
        b"\r\nendstream",
        b" endstream",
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
        b"trailer",
        b"4 ",
        b"7",
        b" ",
        b"\n",
        b"\r\n",
        b"%",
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
            if !bytes[..at].ends_with(b"stream") {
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

    /// The extent of data that begin at `start` and are said to be `declared` bytes, and what is
    /// said of it, as one look by itself finds it in a window of `want` bytes.
    fn by_itself(
        view: &Bytes<'_>,
        (start, want): (u64, u64),
        declared: Option<u64>,
    ) -> (Range<u64>, Vec<WarningKind>) {
        let window = view.window(start, want).expect("they are here");
        let local = window.local(start).expect("they are in it");
        let mut sink = WarningSink::new();
        let mut search = Searches::new(window.bytes());
        let Ok(range) = resolve_extent(&mut search, local, declared, None, &mut sink);
        let kinds = sink.warnings().iter().map(|warning| warning.kind);
        (
            window.abs(range.start)..window.abs(range.end),
            kinds.collect(),
        )
    }

    /// **A look finds what one by itself finds**, whatever others found before it and in whatever
    /// order they come: in a buffer, in segments, and in as many bytes as a window has of a
    /// source, whether it ends in the middle of a word or not.
    #[test]
    fn a_look_finds_what_one_by_itself_does() {
        let mut state = 0x9e37_79b9_7f4a_7c15;
        let (mut looks, mut recovered, mut cut) = (0u32, 0u32, 0u32);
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
                    let mut within = Within::reaching(&view, &ends, start, want).expect("here");
                    let mut sink = WarningSink::new();
                    let found = resolve_extent(&mut within, start, declared, None, &mut sink);
                    let kinds = sink.warnings().iter().map(|warning| warning.kind);
                    let found = (found.expect("here"), kinds.collect::<Vec<_>>());
                    let expected = by_itself(&view, (start, want), declared);
                    let told = String::from_utf8_lossy(&bytes);
                    assert_eq!(found, expected, "{start}, {want}, {declared:?} of {told:?}");
                    looks += 1;
                    recovered += u32::from(!found.1.is_empty());
                    cut += u32::from(!within.reaches_the_end());
                }
                assert!(missed.get().is_none(), "round {round}");
            }
        }
        assert!(looks > 50_000 && recovered > 30_000 && cut > 5_000);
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
                let stretch = Stretch {
                    end: end as u64,
                    found: hit.map(|at| 100 + at as u64),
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
                    let found = (at < len && looked[at]).then_some(100 + at as u64);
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

    /// The extent of the stream `num` as `doc` had it with every look by itself, in the windows
    /// that it grew for it, and what was said of it.
    fn grown(doc: &CosDocument, num: u32) -> (Range<u64>, Vec<WarningKind>) {
        let object = doc.get(ObjRef::new(num, 0)).expect("it reads");
        let Object::Stream(stream) = &*object else {
            panic!("{num} is a stream");
        };
        let missed = Missed::new();
        let view = doc.buffer.view(&missed);
        let slack = limits::MAX_STREAM_EOL_SKIP as u64 + b"endstream".len() as u64;
        let declared = stream.len_hint.map(|declared| declared + slack);
        let mut want = declared.unwrap_or(limits::OBJECT_WINDOW);
        loop {
            let of = by_itself(&view, (stream.data_start, want), stream.len_hint);
            let to = view.reach(stream.data_start, want);
            if to >= doc.buffer.len() || of.0.end < to {
                return of;
            }
            want *= 2;
        }
    }

    /// **Every stream ends where it did, and the file is looked through once for all of them**:
    /// a few hundred streams that have lost their `endstream`, or whose lengths lie, read in
    /// their order, from the last to the first and in one that is neither, from a buffer, from
    /// segments, from a source, and from a file whose tables are discarded.
    #[test]
    fn streams_that_lost_their_end_are_looked_through_once() {
        const COUNT: usize = 400;
        let lost = |stated: &str| format!("<< {stated} >> stream\nabcdefgh\nendobj\n");
        let whole = "<< /Length 99 >> stream\nabcdefgh\nendstream endobj\n".to_string();
        let long = "/Length 999999".to_string();
        let far = " ".repeat(9_000);
        for (name, header, body, behind) in [
            ("none in the file", " ", lost("/Length 3"), ""),
            ("no length", " ", lost(""), "\n"),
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
                if how == "a repair" && header != " " {
                    continue;
                }
                let alone = open(how);
                // A scan goes on behind the end of a stream, and has what is behind that.
                let is_a_stream = |num: &u32| {
                    let object = alone.get(ObjRef::new(*num, 0)).expect("it reads");
                    object.as_stream().is_some()
                };
                let numbers: Vec<u32> = (3..3 + COUNT as u32).filter(is_a_stream).collect();
                assert!(how == "a repair" || numbers.len() == COUNT, "{name}, {how}");
                let expected: Vec<_> = numbers.iter().map(|num| grown(&alone, *num)).collect();
                for order in 0..3 {
                    let doc = open(how);
                    let mut places: Vec<usize> = (0..numbers.len()).collect();
                    match order {
                        0 => {}
                        1 => places.reverse(),
                        _ => places.sort_by_key(|at| (at * 7) % 13),
                    }
                    let work = Work::new();
                    for at in places {
                        let r = ObjRef::new(numbers[at], 0);
                        let object = doc.get(r).expect("it reads");
                        let stream = object.as_stream().expect("a stream");
                        let (missed, mut sink) = (Missed::new(), WarningSink::new());
                        let range = doc.stream_range(r, stream, &missed, &mut sink);
                        assert_eq!(range.as_ref(), Some(&expected[at].0), "{name}, {how}: {r}");
                        sink.steps().tally(&work);
                        doc.stream_decoded_counted(r, Some(&work))
                            .expect("it decodes");
                    }
                    let scanned = work.stats().bytes_scanned;
                    // Once for each of the two, with the last bytes of each window again, which
                    // may be the first of a word. By itself each would go through half the file.
                    let most = 2 * bytes.len() as u64 + 40 * COUNT as u64;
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
                    for (num, (_, kinds)) in numbers.iter().zip(&expected) {
                        of_each.extend(kinds.iter().map(|kind| (Some(*num), *kind)));
                    }
                    assert_eq!(said, of_each, "{name}, {how}");
                }
            }
        }
    }
}
