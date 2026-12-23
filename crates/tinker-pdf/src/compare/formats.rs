//! How the words of two documents are set: the font, the size and the colour
//! of each letter, and where two words that read the same differ in one.
//!
//! A font is named by its `/BaseFont` without the tag of a subset (9.6.4),
//! which each writer makes anew. A colour is the one the engine paints, so
//! black is black whichever space says it. Two sizes and two colours that no
//! reader could tell apart are one ([`SAME_SIZE`], [`SAME_COLOR`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_content::{Rgb, TextChar};

use super::{ChangeClass, ChangeFormat, ChangeSide, ComparisonChange};

/// How far two sizes that are one can be apart, in points: a writer that sets
/// a page at 600 dots to the inch rounds a size by up to half a dot, 0.06.
const SAME_SIZE: f64 = 0.07;

/// How far each channel of two colours that are one can be apart, of 255: one
/// colour stated in two spaces comes back by two conversions.
const SAME_COLOR: u8 = 2;

/// The number of a format nothing is known of: that of a character a text
/// states and no glyph draws. It is no other one than any.
pub(super) const UNKNOWN: u32 = u32::MAX;

/// Every distinct way a letter of the two documents is set, by number, and
/// every distinct way a word's letters are.
#[derive(Default)]
pub(super) struct Formats {
    formats: Vec<ChangeFormat>,
    numbers: BTreeMap<Setting<String>, u32>,
    /// The number of each font, size and colour met, the font by its whole
    /// name.
    met: BTreeMap<Setting<Arc<str>>, u32>,
    /// The last met: most letters are set as the one before.
    last: Option<(Setting<Arc<str>>, u32)>,
    /// Each word's formats in order, each with how many letters have it.
    words: Vec<Vec<(usize, u32)>>,
    word_numbers: BTreeMap<Vec<(usize, u32)>, u32>,
}

/// A font's name, a size in thousandths of a unit, which leaves out what a
/// product of matrices is off by, and a colour.
type Setting<Name> = (Option<Name>, i64, Option<[u8; 3]>);

/// Words one after the other that two documents set in two formats, the same
/// two for each.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reset {
    /// The old document's words, by the numbers they were given with.
    pub(super) old: Vec<usize>,
    /// The new one's.
    pub(super) new: Vec<usize>,
    /// The numbers of the two formats.
    formats: (u32, u32),
}

impl Formats {
    /// The number of the format `c` is set in, painted `color`.
    pub(super) fn number(&mut self, c: &TextChar, color: Option<Rgb>) -> u32 {
        let color = color.map(|color| [color.r, color.g, color.b]);
        let size = (c.size * 1000.0).round() as i64;
        let setting = (c.font.clone(), size, color);
        if let Some((_, number)) = self.last.as_ref().filter(|(last, _)| *last == setting) {
            return *number;
        }
        let number = match self.met.get(&setting) {
            Some(number) => *number,
            None => {
                let font = c.font.as_ref().map(|name| crate::fontlist::untagged(name));
                let next = u32::try_from(self.formats.len()).unwrap_or(UNKNOWN);
                let number = *self
                    .numbers
                    .entry((font.clone(), size, color))
                    .or_insert(next);
                if number == next {
                    self.formats.push(ChangeFormat {
                        font,
                        size: size as f64 / 1000.0,
                        color,
                    });
                }
                self.met.insert(setting.clone(), number);
                number
            }
        };
        self.last = Some((setting, number));
        number
    }

    /// The number of a word whose letters are set as `letters` say: each a
    /// count of letters and their format's number.
    pub(super) fn word(&mut self, letters: impl IntoIterator<Item = (usize, u32)>) -> u32 {
        let mut word: Vec<(usize, u32)> = Vec::with_capacity(1);
        for (count, format) in letters {
            match word.last_mut() {
                Some(last) if last.1 == format => last.0 += count,
                _ if count > 0 => word.push((count, format)),
                _ => {}
            }
        }
        if let Some(number) = self.word_numbers.get(&word) {
            return *number;
        }
        let number = u32::try_from(self.words.len()).unwrap_or(UNKNOWN);
        self.words.push(word.clone());
        self.word_numbers.insert(word, number);
        number
    }

    /// The number of the word that is `first` and `second` in one.
    pub(super) fn joined(&mut self, first: u32, second: u32) -> u32 {
        let letters = [first, second]
            .into_iter()
            .flat_map(|word| self.letters(word));
        let letters: Vec<(usize, u32)> = letters.copied().collect();
        self.word(letters)
    }

    fn letters(&self, word: u32) -> &[(usize, u32)] {
        let word = usize::try_from(word).ok().and_then(|at| self.words.get(at));
        word.map_or(&[], Vec::as_slice)
    }

    fn get(&self, number: u32) -> Option<&ChangeFormat> {
        usize::try_from(number)
            .ok()
            .and_then(|at| self.formats.get(at))
    }

    /// Whether the formats `a` and `b` are one to a reader.
    fn alike(&self, a: u32, b: u32) -> bool {
        a == b
            || self.get(a).zip(self.get(b)).is_none_or(|(a, b)| {
                let near = match (a.color, b.color) {
                    (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= SAME_COLOR),
                    (a, b) => a == b,
                };
                near && a.font == b.font && (a.size - b.size).abs() <= SAME_SIZE
            })
    }

    /// The formats of the first letter that the words `a` and `b`, spelled
    /// the same, have in two; `None` for two words set alike.
    pub(super) fn apart(&self, a: u32, b: u32) -> Option<(u32, u32)> {
        if a == b {
            return None;
        }
        let (mut old, mut new) = (self.letters(a).iter(), self.letters(b).iter());
        let (mut x, mut y) = (*old.next()?, *new.next()?);
        loop {
            if !self.alike(x.1, y.1) {
                return Some((x.1, y.1));
            }
            let both = x.0.min(y.0);
            (x.0, y.0) = (x.0 - both, y.0 - both);
            if x.0 == 0 {
                x = *old.next()?;
            }
            if y.0 == 0 {
                y = *new.next()?;
            }
        }
    }

    /// The words of `pairs` that are set in two formats, those with the same
    /// two one after the other together. A pair is a word of each document,
    /// spelled the same, by the caller's numbers, and the numbers of how the
    /// two are set.
    pub(super) fn reset(
        &self,
        pairs: impl Iterator<Item = ((usize, usize), (u32, u32))>,
    ) -> Vec<Reset> {
        let mut out: Vec<Reset> = Vec::new();
        let mut open = false;
        for ((old, new), (a, b)) in pairs {
            let Some(formats) = self.apart(a, b) else {
                open = false;
                continue;
            };
            let alike = |last: &Reset| {
                self.alike(formats.0, last.formats.0) && self.alike(formats.1, last.formats.1)
            };
            match out.last_mut().filter(|last| open && alike(last)) {
                Some(last) => {
                    last.old.push(old);
                    last.new.push(new);
                }
                None => out.push(Reset {
                    old: vec![old],
                    new: vec![new],
                    formats,
                }),
            }
            open = true;
        }
        out
    }

    /// The change `reset` is, its words those of `old` and `new`.
    pub(super) fn change(
        &self,
        reset: &Reset,
        mut old: ChangeSide,
        mut new: ChangeSide,
    ) -> ComparisonChange {
        old.format = self.get(reset.formats.0).cloned();
        new.format = self.get(reset.formats.1).cloned();
        ComparisonChange {
            class: ChangeClass::Format,
            old,
            new,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::{CharFlags, Quad};

    fn set(formats: &mut Formats, font: &str, size: f64, color: Option<[u8; 3]>) -> u32 {
        let c = TextChar {
            text: "x".to_owned(),
            quad: Quad {
                ul: (0.0, 1.0),
                ur: (1.0, 1.0),
                ll: (0.0, 0.0),
                lr: (1.0, 0.0),
            },
            size,
            origin: (0.0, 0.0),
            mcid: None,
            stream: 0,
            font: Some(Arc::from(font)),
            stated: None,
            artifact: false,
            glyph: Some(0),
            inserted: false,
            show: None,
            flags: CharFlags::default(),
            lang: None,
        };
        formats.number(&c, color.map(|[r, g, b]| Rgb { r, g, b }))
    }

    /// A subset's tag, a size rounded to a printer's dots and a colour rounded
    /// by a conversion make no other format; another font, size or colour is
    /// one, and so is a colour where there was none.
    #[test]
    fn what_no_reader_tells_apart_is_one_format() {
        let mut formats = Formats::default();
        let black = Some([0, 0, 0]);
        let one = set(&mut formats, "ABCDEF+Alpha", 11.0, black);
        // The subset's tag and what a product of matrices is off by are not
        // even told apart.
        assert_eq!(set(&mut formats, "Alpha", 11.0, black), one);
        assert_eq!(set(&mut formats, "GHIJKL+Alpha", 11.0 + 1e-9, black), one);
        let near = set(&mut formats, "Alpha", 11.04, Some([2, 1, 0]));
        assert_ne!(near, one);
        for alike in [one, near, UNKNOWN] {
            assert!(formats.alike(one, alike) && formats.alike(alike, one));
        }
        for other in [
            set(&mut formats, "Alpha-Bold", 11.0, black),
            set(&mut formats, "Alpha", 11.1, black),
            set(&mut formats, "Alpha", 11.0, Some([3, 0, 0])),
            set(&mut formats, "Alpha", 11.0, None),
        ] {
            assert!(!formats.alike(one, other) && !formats.alike(other, one));
        }
        let format = ChangeFormat {
            font: Some("Alpha".to_owned()),
            size: 11.0,
            color: black,
        };
        assert_eq!(formats.get(one), Some(&format));
        assert_eq!(formats.get(UNKNOWN), None);
    }

    /// Two words are compared letter by letter, however many glyphs each
    /// letter took and wherever the two change format, and a word put
    /// together of two has the letters of both.
    #[test]
    fn two_words_are_compared_letter_by_letter() {
        let mut formats = Formats::default();
        let plain = set(&mut formats, "Alpha", 11.0, None);
        let bold = set(&mut formats, "Alpha-Bold", 11.0, None);
        let mut word = |letters: &[(usize, u32)]| formats.word(letters.iter().copied());
        let all = word(&[(4, plain)]);
        assert_eq!(word(&[(1, plain), (0, bold), (3, plain)]), all);
        let half = word(&[(2, plain), (2, bold)]);
        let less = word(&[(1, plain), (3, bold)]);
        let start = word(&[(2, bold), (2, plain)]);
        let some = word(&[(1, plain), (3, UNKNOWN)]);
        let none = word(&[]);
        let (two, more) = (word(&[(2, plain)]), word(&[(2, bold)]));
        assert_eq!(formats.joined(two, more), half);
        assert_eq!(formats.apart(all, all), None);
        assert_eq!(formats.apart(all, half), Some((plain, bold)));
        assert_eq!(formats.apart(half, less), Some((plain, bold)));
        assert_eq!(formats.apart(start, all), Some((bold, plain)));
        assert_eq!(formats.apart(half, some), None);
        assert_eq!(formats.apart(all, none), None);
    }

    /// Words one after the other in the same two formats are one change; a
    /// word set alike between two parts them, and so does another format.
    #[test]
    fn words_set_another_way_together_are_one_change() {
        let mut formats = Formats::default();
        let [plain, bold, large] = [("Alpha", 11.0), ("Alpha-Bold", 11.0), ("Alpha", 14.0)]
            .map(|(font, size)| set(&mut formats, font, size, None));
        let [plain, bold, large] = [plain, bold, large].map(|format| formats.word([(4, format)]));
        let pairs = [bold, bold, plain, bold, large, large];
        let pairs = pairs.into_iter().enumerate();
        let pairs = pairs.map(|(at, new)| ((at, 10 + at), (plain, new)));
        let reset = formats.reset(pairs);
        let words: Vec<(Vec<usize>, Vec<usize>)> = reset
            .into_iter()
            .map(|reset| (reset.old, reset.new))
            .collect();
        assert_eq!(
            words,
            [
                (vec![0, 1], vec![10, 11]),
                (vec![3], vec![13]),
                (vec![4, 5], vec![14, 15]),
            ]
        );
    }
}
