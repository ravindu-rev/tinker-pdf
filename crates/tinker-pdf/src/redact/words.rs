//! The words of a document as a redaction tells them: those it takes off a page, and those
//! that a page shows yet.
//!
//! What was under a rectangle is said elsewhere in another spelling: in capitals, without
//! its accents, run together with other words in a name. So a word is a run of letters or
//! one of digits, cut where a small letter meets a capital, and is compared folded; and of a
//! script that is written without spaces each character is one.
//!
//! One word may stand anywhere and still be said together with the next where the two are not
//! any more: a first name that the document is full of beside the surname that went. So two
//! that stand side by side count as well as each.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hasher};
use std::ops::Range;

use tinker_pdf_content::{
    Device, ExtractionOptions, Glyph, GraphicsState, SearchOptions, TextDevice, TextLine,
};
use tinker_pdf_shape::unicode::{default_ignorable, script, Script};
use tinker_pdf_unicode::unicode::is_combining;

use super::{Matrix, Pen};
use crate::text_order::into_logical_order;

/// A word of some text.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Word {
    /// Where it is, in bytes.
    pub(super) at: Range<usize>,
    /// What it is compared by.
    folded: String,
}

impl Word {
    /// Whether it tells anything without the word beside it.
    fn is_enough(&self) -> bool {
        self.folded.chars().nth(1).is_some()
    }

    fn is_number(&self) -> bool {
        self.folded.chars().all(char::is_numeric)
    }

    /// Whether it tells which text it is of: one of two letters does not, a number of three
    /// digits, or a word that every text has.
    fn is_telling(&self) -> bool {
        let least = if self.is_number() { 4 } else { 3 };
        let is_long = self.folded.chars().nth(least - 1).is_some();
        is_long && !COMMON.contains(&&self.folded[..])
    }

    /// Whether the two tell something side by side that neither does alone.
    fn tells_with(&self, next: &Word) -> bool {
        let are_numbers = self.is_number() && next.is_number();
        self.is_telling() || next.is_telling() || are_numbers
    }
}

/// Words that tell nothing of what they stand in, those among them that a program gives a name
/// for: a box that is ticked is mostly in the state `Yes`, and one that is not has to be in
/// `Off` (12.7.5.2.3).
const COMMON: [&str; 50] = [
    "about", "after", "all", "and", "any", "are", "been", "but", "can", "for", "from", "had",
    "has", "have", "her", "his", "into", "its", "may", "more", "not", "off", "one", "our", "she",
    "than", "that", "the", "their", "them", "then", "there", "they", "this", "was", "were",
    "which", "who", "will", "with", "would", "yes", "you", "your", "com", "http", "https", "org",
    "pdf", "www",
];

/// What a character is to a word.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Letter {
        is_capital: bool,
        is_small: bool,
    },
    Digit,
    /// Of a script written without spaces: a word by itself.
    Alone,
    /// Of whatever it follows: a mark, or one that is not seen.
    Same,
    None,
}

impl Of {
    fn read(c: char) -> Of {
        if c.is_alphabetic() {
            use Script::{Han, Hiragana, Katakana, Khmer, Lao, Myanmar, Thai};
            let script = script(c);
            return match script {
                Han | Hiragana | Katakana | Khmer | Lao | Myanmar | Thai => Of::Alone,
                _ => Of::Letter {
                    is_capital: c.is_uppercase(),
                    is_small: c.is_lowercase(),
                },
            };
        }
        match c {
            _ if c.is_numeric() => Of::Digit,
            _ if !c.is_ascii() && (is_combining(c) || default_ignorable(c)) => Of::Same,
            _ => Of::None,
        }
    }

    /// Whether `next`, which stands right after it, is of the same word.
    fn goes_on(self, next: Of) -> bool {
        match (self, next) {
            (Of::Letter { is_small, .. }, Of::Letter { is_capital, .. }) => {
                !(is_small && is_capital)
            }
            (Of::Digit, Of::Digit) => true,
            _ => false,
        }
    }
}

/// Puts `c` as it is compared after `out`.
fn fold(c: char, out: &mut String) {
    const FOLDED: SearchOptions = SearchOptions {
        case_sensitive: false,
        whole_word: false,
        diacritic_insensitive: true,
    };
    if default_ignorable(c) {
        return;
    }
    let mut own = [0; 4];
    // The long s and the ligatures of the Latin script are the letters they are of.
    let said = match c {
        '\u{17f}' => "s",
        '\u{fb00}' => "ff",
        '\u{fb01}' => "fi",
        '\u{fb02}' => "fl",
        '\u{fb03}' => "ffi",
        '\u{fb04}' => "ffl",
        '\u{fb05}' | '\u{fb06}' => "st",
        _ => c.encode_utf8(&mut own),
    };
    out.push_str(&FOLDED.fold(said));
}

/// The words of `text`, in order.
pub(super) fn words_in(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    // What the character before is, where that is of the last word.
    let mut open: Option<Of> = None;
    for (at, c) in text.char_indices() {
        let of = Of::read(c);
        let end = at + c.len_utf8();
        let goes_on = open.is_some_and(|before| of == Of::Same || before.goes_on(of));
        if let Some(word) = words.last_mut().filter(|_| goes_on) {
            word.at.end = end;
            fold(c, &mut word.folded);
        } else if matches!(of, Of::None | Of::Same) {
            open = None;
        } else {
            let mut folded = String::new();
            fold(c, &mut folded);
            let at = at..end;
            words.push(Word { at, folded });
        }
        if !matches!(of, Of::None | Of::Same) {
            open = Some(of);
        }
    }
    words
}

/// What stands for the word `one`, and for that and `next` side by side: whether two are the
/// same, and [`is_telling`].
fn number(one: &Word, next: Option<&Word>) -> u64 {
    let mut hasher = DefaultHasher::new();
    for word in std::iter::once(one).chain(next) {
        hasher.write(word.folded.as_bytes());
        // No letter is written with it.
        hasher.write_u8(0xff);
    }
    let is_telling = next.map_or(one.is_telling(), |next| one.tells_with(next));
    hasher.finish() & !1 | u64::from(is_telling)
}

/// Whether what `number` stands for tells which text it is of.
pub(super) fn is_telling(number: u64) -> bool {
    number & 1 == 1
}

/// What stands for each word of `text` that tells anything by itself, and for each two that
/// stand side by side.
pub(super) fn numbers_in(text: &str) -> BTreeSet<u64> {
    let words = words_in(text);
    let alone = words.iter().filter(|word| word.is_enough());
    let mut numbers = crate::sort::set(alone.map(|word| number(word, None)));
    let next = words.iter().skip(1);
    numbers.extend(
        words
            .iter()
            .zip(next)
            .map(|(one, next)| number(one, Some(next))),
    );
    numbers
}

/// The places in `text` that say what `is_gone`, those that stand side by side as one. In
/// what `is_named` for a program to read a word counts where it tells which text it is of.
///
/// Two words that are gone side by side, each of which is there yet, both go.
pub(super) fn residue_in(
    text: &str,
    is_named: bool,
    is_gone: impl Fn(u64) -> bool,
) -> Vec<Range<usize>> {
    let words = words_in(text);
    let is_word = |word: &Word| match is_named {
        true => word.is_telling(),
        false => word.is_enough(),
    };
    let alone = words.iter();
    let alone = alone.map(|word| is_word(word) && is_gone(number(word, None)));
    let alone: Vec<bool> = alone.collect();
    let mut goes = alone.clone();
    for (at, pair) in words.windows(2).enumerate() {
        let [one, next] = pair else {
            continue;
        };
        let is_said = alone[at] || alone[at + 1];
        let is_pair = !is_said && one.tells_with(next);
        if is_pair && is_gone(number(one, Some(next))) {
            goes[at] = true;
            goes[at + 1] = true;
        }
    }
    let mut places: Vec<Range<usize>> = Vec::new();
    let mut is_beside = false;
    for (word, goes) in words.iter().zip(goes) {
        match places.last_mut().filter(|_| is_beside && goes) {
            Some(last) => last.end = word.at.end,
            None if goes => places.push(word.at.clone()),
            None => {}
        }
        is_beside = goes;
    }
    places
}

/// The words of a page or of a stream of one, each by what stands for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Words {
    /// Those that went of it, or a letter of which did.
    pub(super) lost: BTreeSet<u64>,
    /// Those that it shows yet.
    pub(super) shown: BTreeSet<u64>,
    /// Those that something which went of it was only said to be (14.9.4).
    unsaid: BTreeSet<u64>,
}

impl Words {
    pub(super) fn join(&mut self, other: &Words) {
        self.lost.extend(&other.lost);
        self.shown.extend(&other.shown);
        self.unsaid.extend(&other.unsaid);
    }

    /// The memory it is held in, or about that.
    pub(super) fn held(&self) -> usize {
        (self.lost.len() + self.shown.len() + self.unsaid.len()) * size_of::<u64>()
    }

    /// What said `text` is no more.
    pub(super) fn loses(&mut self, text: &str) {
        self.lost.extend(numbers_in(text));
    }

    /// What was said to be `text` is no more.
    pub(super) fn unsays(&mut self, text: &str) {
        self.unsaid.extend(numbers_in(text));
    }

    /// Nor is what said `other`, be that gone of it or not.
    pub(super) fn loses_all(&mut self, other: Words) {
        self.lost.extend(other.lost);
        self.lost.extend(other.shown);
        self.unsaid.extend(other.unsaid);
    }

    /// Has it be that of a stream which was cut once more, `after` being what came of that.
    pub(super) fn follows(&mut self, after: Words) {
        self.lost.extend(after.lost);
        self.shown = after.shown;
        self.unsaid.extend(after.unsaid);
    }

    /// What went and is shown no more.
    pub(super) fn missing(&self) -> impl Iterator<Item = u64> + '_ {
        self.lost.difference(&self.shown).copied()
    }

    /// What nothing showed that went, which was only said to be that.
    pub(super) fn missing_text(&self) -> impl Iterator<Item = u64> + '_ {
        let unsaid = self.unsaid.iter().copied();
        unsaid.filter(|word| !self.lost.contains(word) && !self.shown.contains(word))
    }

    pub(super) fn is_any_missing(&self) -> bool {
        self.missing().chain(self.missing_text()).next().is_some()
    }

    fn takes(&mut self, number: u64, is_lost: bool) {
        let of = if is_lost {
            &mut self.lost
        } else {
            &mut self.shown
        };
        of.insert(number);
    }
}

/// The text of one stream, read while that is cut.
pub(super) struct Reading {
    device: TextDevice,
    state: GraphicsState,
    /// Whether each glyph went, in the order they were shown in.
    gone: Vec<bool>,
}

impl Reading {
    pub(super) fn new() -> Reading {
        // Many a document has no spaces, and moves the pen instead.
        let options = ExtractionOptions {
            insert_spaces: true,
            ..ExtractionOptions::default()
        };
        Reading {
            device: TextDevice::with_options(&options),
            state: GraphicsState::default(),
            gone: Vec::new(),
        }
    }

    pub(super) fn begins_text(&mut self) {
        self.device.begin_text();
    }

    pub(super) fn ends_text(&mut self) {
        self.device.end_text();
    }

    /// `pen` shows the string `bytes`. `gone` has which of its codes go, and is empty where
    /// none do.
    pub(super) fn shows(&mut self, bytes: &[u8], pen: &Pen, gone: &[bool]) {
        let Some(selected) = pen.font.as_ref() else {
            return;
        };
        let (frame, is_vertical) = (pen.frame(), pen.vertical());
        let mut along = pen.along;
        for (at, code) in selected.font.decode(bytes).into_iter().enumerate() {
            let (e, f) = match is_vertical {
                true => (0.0, along + pen.rise),
                false => (along, pen.rise),
            };
            let placed = Matrix {
                a: pen.size * pen.horizontal_scale,
                b: 0.0,
                c: 0.0,
                d: pen.size,
                e,
                f,
            };
            let transform = placed.then(frame);
            let baseline = Matrix {
                f: f - pen.rise,
                ..placed
            };
            let baseline = baseline.then(frame);
            along += pen.advance(&code);
            self.device.show_glyph(
                &Glyph {
                    code: code.code,
                    transform: transform.of_content(),
                    baseline: (pen.rise != 0.0).then_some((baseline.e, baseline.f)),
                    advance: pen.width(&code),
                    word_spaced: code.takes_word_spacing(),
                    size: pen.size,
                    vertical: is_vertical,
                    font_id: 0,
                    font_name: None,
                    glyph_id: None,
                    outline_match: None,
                    extent: None,
                    show: None,
                    bold: false,
                    text: code.text,
                },
                &self.state,
            );
            self.gone.push(gone.get(at).copied().unwrap_or(false));
        }
    }

    /// The words of all that was shown.
    pub(super) fn finish(self) -> Words {
        let mut words = Words::default();
        if self.gone.is_empty() {
            return words;
        }
        let mut page = self.device.finish();
        // A page has its right-to-left text as it is seen, and what says it elsewhere has it
        // as it is read.
        into_logical_order(&mut page, None);
        let mut before: Option<Last> = None;
        for line in page.lines() {
            before = words.line(line, &self.gone, before);
        }
        words
    }
}

/// The last word of a line.
struct Last {
    word: Word,
    is_lost: bool,
    /// Whether a hyphen is all that is after it.
    is_broken: bool,
}

impl Words {
    /// Takes in what `line` says, after one that ended with `before`; `gone` has which glyphs
    /// of the page went.
    fn line(&mut self, line: &TextLine, gone: &[bool], before: Option<Last>) -> Option<Last> {
        let mut text = String::new();
        // Where what each glyph says that went is.
        let mut without: Vec<Range<usize>> = Vec::new();
        for c in &line.chars {
            let from = text.len();
            text.push_str(&c.text);
            let glyph = c.glyph.and_then(|glyph| usize::try_from(glyph).ok());
            if glyph.and_then(|glyph| gone.get(glyph)) == Some(&true) {
                without.push(from..text.len());
            }
        }
        let is_lost = |word: &Word| {
            let after = without.partition_point(|at| at.end <= word.at.start);
            let next = without.get(after);
            next.is_some_and(|at| at.start < word.at.end)
        };
        let words = words_in(&text);
        let mut last = before;
        for word in &words {
            let word_is_lost = is_lost(word);
            if word.is_enough() {
                self.takes(number(word, None), word_is_lost);
            }
            if let Some(last) = last {
                let is_lost = last.is_lost || word_is_lost;
                self.takes(number(&last.word, Some(word)), is_lost);
                if last.is_broken {
                    let mut whole = last.word;
                    whole.folded.push_str(&word.folded);
                    self.takes(number(&whole, None), is_lost);
                }
            }
            last = Some(Last {
                word: word.clone(),
                is_lost: word_is_lost,
                is_broken: false,
            });
        }
        let end = words.last().map_or(0, |word| word.at.end);
        let hyphens = ['-', '\u{ad}', '\u{2010}'];
        let rest = text.get(end..).unwrap_or_default().trim();
        let is_broken = rest.chars().eq(['-']) || rest.chars().eq(['\u{2010}']);
        let is_soft = text.get(..end).is_some_and(|text| text.ends_with(hyphens));
        last.map(|last| Last {
            is_broken: !words.is_empty() && (is_broken || is_soft),
            ..last
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(text: &str) -> Vec<String> {
        words_in(text).into_iter().map(|word| word.folded).collect()
    }

    /// A word is a run of letters or of digits, however it is written: in capitals or with
    /// accents, with a mark after the letter, a ligature, or a hyphen that is not seen in it.
    /// A name is run together out of words, each of which begins with a capital.
    #[test]
    fn a_word_is_what_it_is_however_it_is_written() {
        for (text, words) in [
            ("Zo\u{eb} Quill's bay", &["zoe", "quill", "s", "bay"][..]),
            ("ZOE\u{308} QUILL", &["zoe", "quill"]),
            ("zo\u{ad}e of\u{fb01}ce", &["zoe", "office"]),
            (
                "noteOfZoe_2026-07.pdf",
                &["note", "of", "zoe", "2026", "07", "pdf"],
            ),
            ("a1b22", &["a", "1", "b", "22"]),
            ("\u{6771}\u{4eac} 7", &["\u{6771}", "\u{4eac}", "7"]),
            (" - ", &[]),
        ] {
            assert_eq!(folded(text), words, "{text}");
        }
        let text = "of Zoe\u{308}!";
        let word = words_in(text).pop().expect("a word");
        assert_eq!(&text[word.at], "Zoe\u{308}");
    }

    /// What stands for `text`, which is a word or two.
    fn of(text: &str) -> u64 {
        let words = words_in(text);
        number(&words[0], words.get(1))
    }

    /// What `text` says of `gone`, each a word or two side by side.
    fn residue<'a>(text: &'a str, is_named: bool, gone: &[&str]) -> Vec<&'a str> {
        let gone: BTreeSet<u64> = gone.iter().map(|gone| of(gone)).collect();
        let places = residue_in(text, is_named, |word| gone.contains(&word));
        places.into_iter().map(|at| &text[at]).collect()
    }

    /// Every word that went is found, those side by side as one, and two that are there yet
    /// but not side by side any more where they are. In a name a word counts that tells which
    /// text it is of.
    #[test]
    fn what_went_is_found_in_what_is_said() {
        let said = "Ask Zo\u{eb} Quill of the bay, zoe or QUILL";
        let both = ["zoe", "quill"];
        assert_eq!(
            residue(said, false, &both),
            ["Zo\u{eb} Quill", "zoe", "QUILL"]
        );
        assert_eq!(residue(said, false, &["zoe quill"]), ["Zo\u{eb} Quill"]);
        assert_eq!(residue(said, false, &["the"]), ["the"]);
        assert_eq!(residue(said, true, &["the", "of"]), [""; 0]);
        // Two words that every text has tell nothing side by side either; numbers do.
        assert_eq!(residue(said, false, &["of the"]), [""; 0]);
        assert_eq!(residue("555 01 99", false, &["01 99"]), ["01 99"]);
        assert_eq!(residue("sec.zoe-quill.3", true, &both), ["zoe-quill"]);
        assert_eq!(residue("a 12 b", true, &["12"]), [""; 0]);
        assert_eq!(residue("a 1234 b", true, &["1234"]), ["1234"]);
        assert_eq!(residue("a b", false, &["a"]), [""; 0], "of one letter");
        for (text, tells) in [
            ("zoe", true),
            ("zo", false),
            ("The", false),
            ("of the", false),
            ("the zoe", true),
            ("12", false),
            ("1234", true),
            ("12 3", true),
        ] {
            assert_eq!(is_telling(of(text)), tells, "{text}");
        }
    }

    /// What is lost of one stream and shown by the next is not missing of both.
    #[test]
    fn what_another_shows_is_not_missing() {
        let numbers = |text: &str| numbers_in(text);
        let mut words = Words::default();
        words.loses("Zoe Quill");
        let mut other = Words {
            shown: numbers("Quill, zoe"),
            ..Words::default()
        };
        assert_eq!(words.missing().count(), 3);
        words.join(&other);
        let missing: Vec<u64> = words.missing().collect();
        assert_eq!(missing, [of("zoe quill")]);
        // What it was only said to be is told apart.
        words.unsays("Zoe Quay");
        assert_eq!(
            (words.missing().count(), words.missing_text().count()),
            (1, 2)
        );
        // What is cut once more shows what is left of it after that.
        other.follows(Words::default());
        assert_eq!(other, Words::default());
        other.loses_all(Words {
            lost: numbers("one"),
            shown: numbers("two"),
            ..Words::default()
        });
        assert_eq!(other.missing().count(), 2);
    }
}
