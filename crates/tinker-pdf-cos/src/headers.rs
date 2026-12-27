//! The `N G obj` header behind an offset (7.3.10), for whatever looks at all the offsets of a
//! cross-reference.
//!
//! A header is two numbers and the word `obj`, each behind whatever white space and comments
//! stand before it (7.2.2, 7.2.3), and an entry may lead to any byte of a file (7.5.4). So how
//! much one look goes over is bounded by the file alone: a million blanks, a million lines of
//! comments, a number of a million zeros. And any number of entries may lead into the same,
//! each to a byte of its own.
//!
//! [`Headers`] has them go over it once. What is found behind a byte does not depend on where a
//! look began, but on what it is in when it comes there: white space, a comment, the signs or
//! the zeros of a number, or what is left of one. So at every so many bytes it is remembered
//! what a look was in and what it found in the end, and the next one that comes to such a byte
//! in the same has its answer there. There are sixteen things to be in, and the looks at a file
//! go over it at most so often between them, with a few hundred bytes more for each.
//!
//! What is found is what the lexer's tokens say, at every offset of every file: the tests hold
//! it to `xref::object_header_at`, which lexes them. A string, a name or another word is no
//! part of a header by its first character, and is not read to its end to know that.

use core::convert::Infallible;
use std::collections::BTreeMap;

use crate::lexer::{is_regular, is_whitespace};
use crate::object::ObjRef;

/// How far a look goes before it looks for what is remembered. `4294967295 65535 obj` is
/// twenty, so what an honest entry leads to is found with nothing remembered.
pub(crate) const PLAIN: u64 = 64;

/// How far apart the bytes are at which something is remembered.
const MARK: u64 = 256;

/// The bytes that headers are read from, wherever they lie.
pub(crate) trait ByteAt {
    /// Why a byte is not to be had.
    type Missing;

    /// The byte at `at`, or `None` at the end of the file. A look asks for its bytes in their
    /// order, and for none that is not next to one it had.
    fn byte(&mut self, at: u64) -> Result<Option<u8>, Self::Missing>;
}

impl ByteAt for &[u8] {
    type Missing = Infallible;

    #[inline]
    fn byte(&mut self, at: u64) -> Result<Option<u8>, Infallible> {
        let at = usize::try_from(at).ok();
        Ok(at.and_then(|at| self.get(at)).copied())
    }
}

/// The first bytes behind an offset, which tell for all but a few of them.
struct Nearby<'a> {
    bytes: &'a [u8],
    /// Whether the file ends where they do.
    is_all: bool,
}

/// The header is not decided within the bytes at hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Further;

impl ByteAt for Nearby<'_> {
    type Missing = Further;

    #[inline]
    fn byte(&mut self, at: u64) -> Result<Option<u8>, Further> {
        let byte = usize::try_from(at).ok().and_then(|at| self.bytes.get(at));
        match byte {
            None if !self.is_all => Err(Further),
            byte => Ok(byte.copied()),
        }
    }
}

/// What a look is in when it comes to a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum In {
    /// White space, or where it may stand.
    Space,
    /// A comment, which goes to the end of its line.
    Comment,
    /// The signs that a number begins with, and whether there is a minus among them.
    Signs { minus: bool },
    /// The zeros behind those.
    Zeros { minus: bool },
    /// What is left of a number that is read, up to the first character that is not regular.
    Rest,
}

/// Where a look stands: before or in which of the three tokens, from 0, and in what there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Stand {
    token: u8,
    within: In,
}

/// A header, and where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) header: ObjRef,
    /// Where its object number begins, behind the white space and the comments before it.
    pub(crate) num_at: u64,
    /// Where its generation does.
    pub(crate) gen_at: u64,
    /// Whether the word behind them is `obj`, and not a longer one that begins so, which is
    /// none to the lexer.
    pub(crate) is_whole: bool,
}

impl Stand {
    /// What a look finds that has read `own` where it stands here, `rest` being what another
    /// look that stood here too found. Theirs is what both read from here on.
    fn joined(self, own: Placed, rest: Placed) -> Placed {
        let begun = self.token + u8::from(!matches!(self.within, In::Space | In::Comment));
        let read = self.token + u8::from(self.within == In::Rest);
        let of = |is_own| if is_own { own } else { rest };
        Placed {
            header: ObjRef::new(of(read > 0).header.num, of(read > 1).header.gen),
            num_at: of(begun > 0).num_at,
            gen_at: of(begun > 1).gen_at,
            is_whole: rest.is_whole,
        }
    }
}

/// What the looks at the headers of one file remember for one another.
#[derive(Debug)]
pub(crate) struct Headers {
    /// What was found by a look that came to a byte, by the byte and by what it was in there.
    known: BTreeMap<(u64, Stand), Option<Placed>>,
    /// How many bytes were gone over by the looks that went further than `plain`.
    gone: u64,
    plain: u64,
    mark: u64,
}

impl Default for Headers {
    fn default() -> Headers {
        Headers::with(PLAIN, MARK)
    }
}

impl Headers {
    /// One whose looks go `plain` bytes before they look for what is remembered, which is at
    /// every `mark`th byte of the file.
    const fn with(plain: u64, mark: u64) -> Headers {
        Headers {
            known: BTreeMap::new(),
            gone: 0,
            plain,
            mark,
        }
    }

    /// How many bytes were gone over by the looks that went further than the next few, which is
    /// what [`crate::work::Stats::bytes_scanned`] counts of them. A look that did not is what the
    /// reading of its entry counts.
    pub(crate) fn gone(&self) -> u64 {
        self.gone
    }

    /// Remembers what `other`, which looked at the same file, does.
    pub(crate) fn join(&mut self, mut other: Headers) {
        if other.known.len() > self.known.len() {
            core::mem::swap(&mut self.known, &mut other.known);
        }
        self.known.extend(other.known);
        self.gone = self.gone.saturating_add(other.gone);
    }

    /// The header behind `offset`, if there is one: what stands there or behind the white space
    /// and the comments that do.
    ///
    /// # Errors
    ///
    /// The byte it takes that `bytes` does not have, and then nothing is remembered.
    pub(crate) fn at<B: ByteAt>(
        &mut self,
        bytes: &mut B,
        offset: u64,
    ) -> Result<Option<ObjRef>, B::Missing> {
        let found = self.placed(bytes, offset)?;
        let found = found.filter(|found| found.is_whole);
        Ok(found.map(|found| found.header))
    }

    /// The same, with where it stands, and with one whose word only begins as it should.
    ///
    /// # Errors
    ///
    /// As [`Headers::at`].
    pub(crate) fn placed<B: ByteAt>(
        &mut self,
        bytes: &mut B,
        offset: u64,
    ) -> Result<Option<Placed>, B::Missing> {
        let mut stand = Stand {
            token: 0,
            within: In::Space,
        };
        let mut own = Placed {
            header: ObjRef::new(0, 0),
            num_at: offset,
            gen_at: offset,
            is_whole: false,
        };
        let mut at = offset;
        let mut mark = self.mark_from(offset.saturating_add(self.plain));
        let mut passed: Vec<(u64, Stand)> = Vec::new();
        let found = loop {
            if at >= mark {
                if at == mark {
                    if let Some(rest) = self.known.get(&(at, stand)) {
                        break rest.map(|rest| stand.joined(own, rest));
                    }
                    passed.push((at, stand));
                }
                mark = self.mark_from(at.saturating_add(1));
            }
            let Some(byte) = bytes.byte(at)? else {
                // The end of the file ends a number, and there is no word behind it.
                break None;
            };
            let minus = match stand.within {
                In::Space if is_whitespace(byte) => {
                    at += 1;
                    continue;
                }
                In::Space if byte == b'%' => {
                    stand.within = In::Comment;
                    at += 1;
                    continue;
                }
                In::Space if stand.token == 2 => {
                    let word = the_word(bytes, at)?;
                    break word.map(|is_whole| Placed { is_whole, ..own });
                }
                In::Space => {
                    if stand.token == 0 {
                        own.num_at = at;
                    } else {
                        own.gen_at = at;
                    }
                    false
                }
                In::Comment => {
                    // The end of its line is white space behind it.
                    if matches!(byte, b'\r' | b'\n') {
                        stand.within = In::Space;
                    } else {
                        at += 1;
                    }
                    continue;
                }
                In::Rest if is_regular(byte) => {
                    at += 1;
                    continue;
                }
                In::Rest => {
                    stand.token += 1;
                    stand.within = In::Space;
                    continue;
                }
                In::Signs { minus } | In::Zeros { minus } => minus,
            };
            // A number (7.3.3), as the lexer has one: any signs, of which one minus is enough,
            // and digits, of which there may be none behind a sign.
            let has_digits = matches!(stand.within, In::Zeros { .. });
            let value = match byte {
                b'+' | b'-' if !has_digits => {
                    stand.within = In::Signs {
                        minus: minus || byte == b'-',
                    };
                    at += 1;
                    continue;
                }
                b'0' => {
                    stand.within = In::Zeros { minus };
                    at += 1;
                    continue;
                }
                // Neither an object number nor a generation is below zero (7.3.10).
                b'1'..=b'9' if !minus => digits(bytes, &mut at)?,
                b'1'..=b'9' => None,
                _ if stand.within == In::Space => None,
                _ => Some(0),
            };
            let Some(value) = value else { break None };
            if is_a_real(bytes, at)? {
                break None;
            }
            if stand.token == 0 {
                own.header.num = value;
            } else {
                let Ok(value) = u16::try_from(value) else {
                    break None;
                };
                own.header.gen = value;
            }
            stand.within = In::Rest;
        };
        let gone = at.saturating_sub(offset);
        if gone > self.plain {
            self.gone = self.gone.saturating_add(gone);
        }
        let passed = passed.into_iter();
        self.known.extend(passed.map(|stood| (stood, found)));
        Ok(found)
    }

    /// The first byte from `at` on at which something is remembered.
    fn mark_from(&self, at: u64) -> u64 {
        at.checked_next_multiple_of(self.mark).unwrap_or(u64::MAX)
    }
}

/// The header behind `offset` in `bytes`, where no more than the next few of them tell.
///
/// # Errors
///
/// They do not: it takes [`Headers`] to find it, or more bytes, where they do not go to the end
/// of the file, which `is_all` says.
pub(crate) fn nearby(bytes: &[u8], offset: u64, is_all: bool) -> Result<Option<ObjRef>, Further> {
    let end = usize::try_from(offset.saturating_add(PLAIN)).unwrap_or(usize::MAX);
    let mut nearby = match bytes.get(..end) {
        Some(bytes) => Nearby {
            bytes,
            is_all: false,
        },
        None => Nearby { bytes, is_all },
    };
    Headers::default().at(&mut nearby, offset)
}

/// The number whose digits begin at `at`, the first of which is no zero, and `at` moved behind
/// them: `None` for one that is past every object number.
fn digits<B: ByteAt>(bytes: &mut B, at: &mut u64) -> Result<Option<u32>, B::Missing> {
    let mut value = 0u32;
    while let Some(digit @ b'0'..=b'9') = bytes.byte(*at)? {
        let next = value.checked_mul(10);
        let Some(next) = next.and_then(|value| value.checked_add(u32::from(digit - b'0'))) else {
            return Ok(None);
        };
        value = next;
        *at += 1;
    }
    Ok(Some(value))
}

/// Whether the number whose digits end at `at` is a real: whether a point stands there, or an
/// exponent, which the lexer reads as one (7.3.3 has none).
fn is_a_real<B: ByteAt>(bytes: &mut B, at: u64) -> Result<bool, B::Missing> {
    let mut at = at;
    match bytes.byte(at)? {
        Some(b'.') => return Ok(true),
        Some(b'e' | b'E') => at += 1,
        _ => return Ok(false),
    }
    if matches!(bytes.byte(at)?, Some(b'+' | b'-')) {
        at += 1;
    }
    Ok(bytes.byte(at)?.is_some_and(|byte| byte.is_ascii_digit()))
}

/// Whether the word at `at` is `obj` and no more than that, if it begins so.
fn the_word<B: ByteAt>(bytes: &mut B, at: u64) -> Result<Option<bool>, B::Missing> {
    let mut at = at;
    for letter in b"obj" {
        if bytes.byte(at)? != Some(*letter) {
            return Ok(None);
        }
        at += 1;
    }
    Ok(Some(!bytes.byte(at)?.is_some_and(is_regular)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{exact_header, header_at};
    use crate::xref::object_header_at;

    /// The next of a row of numbers that is the same in every run (xorshift64*).
    fn next(state: &mut u64) -> u64 {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32
    }

    /// Bytes of which a header may be made, some that spoil one, and whole ones.
    const PIECES: &[&[u8]] = &[
        b" ",
        b"\n",
        b"\r",
        b"\r\n",
        b"\t",
        b"\0",
        b"\x0c",
        b"   ",
        b"%",
        b"%%",
        b"% \n",
        b"%5 0 obj\n",
        b"0",
        b"00",
        b"000000000000000000000000",
        b"1",
        b"5",
        b"12",
        b"65535",
        b"65536",
        b"4294967295",
        b"4294967296",
        b"18446744073709551616",
        b"9999999999999999999999",
        b"+",
        b"-",
        b"+-",
        b"--",
        b".",
        b"e",
        b"E",
        b"e5",
        b"e+",
        b"e-7",
        b"o",
        b"b",
        b"j",
        b"ob",
        b"obj",
        b"objx",
        b"obj<<",
        b"obj%",
        b" 0 obj ",
        b"7 0 obj",
        b"(",
        b")",
        b"<",
        b">",
        b"[",
        b"]",
        b"{",
        b"}",
        b"/",
        b"#",
        b"x",
        b"\x80",
        b"\xff",
    ];

    /// Bytes of `count` pieces, of which a few come again and again.
    fn made(state: &mut u64, count: usize) -> Vec<u8> {
        let kinds = 2 + next(state) as usize % 9;
        let kinds: Vec<&[u8]> = (0..kinds)
            .map(|_| PIECES[next(state) as usize % PIECES.len()])
            .collect();
        let mut out = Vec::new();
        for _ in 0..count {
            let piece = match next(state) % 8 {
                0 => PIECES[next(state) as usize % PIECES.len()],
                _ => kinds[next(state) as usize % kinds.len()],
            };
            // A run of one piece is what a mark is passed in.
            for _ in 0..1 + (next(state) % 24).saturating_sub(18) {
                out.extend_from_slice(piece);
            }
        }
        out
    }

    /// **What is found is what the lexer's tokens say**, at every offset of generated bytes and
    /// past their end, however few bytes apart something is remembered, in whatever order the
    /// offsets are looked at, and with everything remembered already. So is where it stands, and
    /// what the strict validator makes of it is what its own reading of the bytes says.
    #[test]
    fn a_header_is_what_the_lexer_reads_at_every_offset() {
        let mut state = 0x9e37_79b9_7f4a_7c15;
        let (mut looks, mut found, mut exact) = (0u64, 0u64, 0u64);
        for round in 0..6_000u64 {
            let count = 4 + next(&mut state) as usize % 40;
            let bytes = made(&mut state, count);
            let whole: Vec<Option<ObjRef>> = (0..bytes.len() as u64 + 2)
                .map(|at| object_header_at(&bytes, at))
                .collect();
            let spacing = [(0, 1), (0, 2), (1, 3), (5, 7), (0, 16), (PLAIN, MARK)];
            let (plain, mark) = spacing[round as usize % spacing.len()];
            let mut headers = Headers::with(plain, mark);
            let mut order: Vec<u64> = (0..whole.len() as u64).collect();
            match round % 3 {
                0 => {}
                1 => order.reverse(),
                _ => {
                    for i in (1..order.len()).rev() {
                        order.swap(i, next(&mut state) as usize % (i + 1));
                    }
                }
            }
            for _again in 0..2 {
                for at in &order {
                    let Ok(placed) = headers.placed(&mut &bytes[..], *at);
                    let told = || String::from_utf8_lossy(&bytes).into_owned();
                    let header = placed.filter(|placed| placed.is_whole);
                    let header = header.map(|placed| placed.header);
                    assert_eq!(header, whole[*at as usize], "at {at} of {:?}", told());
                    if let Some(placed) = placed {
                        // Each number is where the lexer comes to it, over nothing it passes.
                        let mut lexer = crate::lexer::Lexer::at(&bytes, *at);
                        for number in [placed.num_at, placed.gen_at] {
                            let token = lexer.next_token(&mut crate::warn::WarningSink::new());
                            assert_eq!(token.start, number, "at {at} of {:?}", told());
                        }
                    }
                    let strict = exact_header(&bytes, *at, placed);
                    let its_own = header_at(&bytes, *at);
                    assert_eq!(strict, its_own, "strictly, at {at} of {:?}", told());
                    looks += 1;
                    found += u64::from(header.is_some());
                    exact += u64::from(strict.is_some());
                }
            }
            for (at, whole) in whole.iter().enumerate() {
                let near = nearby(&bytes, at as u64, true);
                assert!(near == Ok(*whole) || near == Err(Further), "at {at}");
                // Cut anywhere, it is decided as it is or not at all.
                let cut = at + next(&mut state) as usize % 40;
                if let Some(cut) = bytes.get(..cut) {
                    let near = nearby(cut, at as u64, false);
                    assert!(near == Ok(*whole) || near == Err(Further), "at {at}, cut");
                }
            }
        }
        assert!(looks > 500_000 && found > 20_000, "{found} of {looks}");
        assert!(exact > 2_000, "{exact} of {looks}");
    }

    /// **The looks at one file go over it a bounded number of times between them**: a few
    /// hundred bytes for each look, and the file once for each thing that there is to be in. A
    /// look that went over all there is before the header each time would go over ten thousand.
    #[test]
    fn what_was_gone_over_is_not_gone_over_again() {
        const LEN: usize = 20_000;
        let of = |piece: &[u8]| piece.repeat(LEN / piece.len());
        let line = [&b"%"[..], &[b' '; 99], b"\n"].concat();
        for (name, run) in [
            ("blanks", of(b" ")),
            ("lines", of(b"\r\n")),
            ("comments", of(b"%\n")),
            ("one comment", [&b"%"[..], &of(b" ")].concat()),
            ("a comment of comments", of(b"%")),
            ("comments of blanks", of(&line)),
            ("zeros", of(b"0")),
            ("nines", of(b"9")),
            ("signs", of(b"+")),
            ("minuses", of(b"-")),
            ("letters", [&b"5"[..], &of(b"x")].concat()),
            ("numbers", of(b"5x")),
            ("small numbers", of(b"5 ")),
            ("strings", of(b"(")),
            ("names", of(b"/x")),
            ("points", of(b".")),
        ] {
            for (before, behind) in [
                (&b""[..], &b"5 0 obj"[..]),
                (b"7 ", b"0 obj"),
                (b"7 0 ", b"obj"),
            ] {
                for between in [&b""[..], b"\n"] {
                    let bytes = [before, &run, between, behind].concat();
                    let mut headers = Headers::default();
                    let mut looks = 0;
                    // Entries that lead to bytes all over it, and as many to its first byte.
                    for at in (0..bytes.len() as u64).step_by(7) {
                        for at in [at, 0] {
                            let Ok(_) = headers.at(&mut &bytes[..], at);
                            looks += 1;
                        }
                    }
                    let most = 16 * bytes.len() as u64 + looks * (PLAIN + 2 * MARK);
                    assert!(headers.gone() <= most, "{name}: {}", headers.gone());
                    assert!(headers.known.len() * 16 <= bytes.len(), "{name}");
                }
            }
        }
    }

    /// A byte that is not to be had is said, and nothing is remembered of the look that wanted
    /// it: the next has the header once it is there.
    #[test]
    fn nothing_is_remembered_of_bytes_that_are_not_there() {
        let bytes = [&b" ".repeat(1_000)[..], b"12 0 obj"].concat();
        let mut headers = Headers::default();
        for upto in [500, 1_000, 1_004, 1_007] {
            let mut some = Nearby {
                bytes: &bytes[..upto],
                is_all: false,
            };
            assert_eq!(headers.at(&mut some, 0), Err(Further), "{upto}");
            assert!(headers.known.is_empty());
        }
        let whole = Some(ObjRef::new(12, 0));
        assert_eq!(headers.at(&mut &bytes[..], 0), Ok(whole));
        assert!(!headers.known.is_empty());
        let gone = headers.gone();
        assert_eq!(headers.at(&mut &bytes[..], 3), Ok(whole));
        assert!(headers.gone() - gone <= PLAIN + MARK + 1);

        let mut other = Headers::default();
        other.join(headers);
        let gone = other.gone();
        assert_eq!(other.at(&mut &bytes[..], 700), Ok(whole));
        assert!(
            other.gone() - gone <= PLAIN + MARK + 1,
            "what one knows the other does"
        );
    }
}
