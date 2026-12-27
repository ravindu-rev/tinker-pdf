//! A page's characters as mathematics reads them: tokens with their ink,
//! turned upright, and the bars drawn among them.
//!
//! A line of [`TextPage`] is what prose reads, and a formula has none: its
//! exponent is a line of its own on one page and joined to its base on the
//! next. So the characters are taken out of their lines, each with where its
//! advance starts and ends, its baseline, its size and the box of its ink,
//! and grouped only where one after another they are a token whatever
//! surrounds them: a word's letters, a number's digits, a name such as `sin`.
//! Everything else is a unit by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_content::{HeldBoxes, Quad, TextChar, TextPage, TextPosition, WritingMode};
use tinker_pdf_font::base14::{Standard14, StandardGlyph};
use tinker_pdf_unicode::math::letters;
use tinker_pdf_unicode::math::operators::{entry, pieces, Form};
use tinker_pdf_unicode::math::StretchAxis;
use tinker_pdf_unicode::unicode;

use super::zones::accent_side;
use crate::tables::TableRule;
use crate::ReadingLimits;

/// How far apart two baselines may be and still be one, in ems.
const SAME_BASELINE: f64 = 0.05;

/// The widest gap between two letters of a word, or two digits of a number,
/// in ems: tracking opens a word by a tenth, and a word space is a quarter.
const WITHIN_TOKEN: f64 = 0.12;

/// How near a mark of punctuation stands to the word it belongs to, in ems.
const TOUCHING: f64 = 0.06;

/// The least space before a colon or a comma that is an operator, in ems: a
/// sentence sets its own against what it follows.
const APART: f64 = 0.12;

/// The foot and the top of the box the text of a page has a character in, in ems
/// off its baseline.
const EM_BOX: (f64, f64) = (-0.2, 0.8);

/// What a character that is a small raised or lowered one, `²`, is read as:
/// how large, and how far from the baseline, in ems.
const SMALL: f64 = 0.6;
const RAISED: f64 = 0.35;
const LOWERED: f64 = -0.15;

/// The longest run of letters that is a product of so many in a face a page
/// draws the letters of its formulas in; a longer one is a name.
const LONGEST_PRODUCT: usize = 3;

/// An axis-aligned box, its corners ordered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) x0: f64,
    pub(super) y0: f64,
    pub(super) x1: f64,
    pub(super) y1: f64,
}

impl Rect {
    /// The box of nothing, which a union leaves as its other operand.
    pub(super) const EMPTY: Rect = Rect {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };

    pub(super) fn union(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub(super) fn height(self) -> f64 {
        self.y1 - self.y0
    }

    pub(super) fn mid_x(self) -> f64 {
        (self.x0 + self.x1) / 2.0
    }

    pub(super) fn mid_y(self) -> f64 {
        (self.y0 + self.y1) / 2.0
    }

    /// How much of `x` the two share, negative for the gap between them.
    pub(super) fn shared_x(self, other: Rect) -> f64 {
        self.x1.min(other.x1) - self.x0.max(other.x0)
    }

    /// How much of `y` the two share, negative for the gap between them.
    pub(super) fn shared_y(self, other: Rect) -> f64 {
        self.y1.min(other.y1) - self.y0.max(other.y0)
    }
}

/// A quarter turn: which way a run of text stands on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Turn(u8);

impl Turn {
    /// Along the page, as it is drawn.
    #[cfg(test)]
    pub(super) const UPRIGHT: Turn = Turn(0);

    /// The turn of a character whose em box is `quad`, and `None` for one at
    /// another angle and one drawn mirrored, which no formula here is read
    /// from.
    fn of(quad: &Quad) -> Option<Turn> {
        /// How far a baseline may lean and still be a quarter turn.
        const LEAN: f64 = 0.02;
        let along = (quad.lr.0 - quad.ll.0, quad.lr.1 - quad.ll.1);
        let up = (quad.ul.0 - quad.ll.0, quad.ul.1 - quad.ll.1);
        if along.0 * up.1 - along.1 * up.0 <= 0.0 {
            return None;
        }
        if along.1.abs() <= LEAN * along.0.abs() {
            Some(Turn(if along.0 > 0.0 { 0 } else { 2 }))
        } else if along.0.abs() <= LEAN * along.1.abs() {
            Some(Turn(if along.1 > 0.0 { 1 } else { 3 }))
        } else {
            None
        }
    }

    /// A point of the page where it stands with the page turned so that this
    /// run of text is upright.
    fn upright(self, (x, y): (f64, f64)) -> (f64, f64) {
        match self.0 {
            0 => (x, y),
            1 => (y, -x),
            2 => (-x, -y),
            _ => (-y, x),
        }
    }

    /// The page's box of a box that stands upright.
    pub(super) fn on_page(self, rect: Rect) -> Quad {
        let back = |x: f64, y: f64| match self.0 {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        Quad {
            ul: back(rect.x0, rect.y1),
            ur: back(rect.x1, rect.y1),
            ll: back(rect.x0, rect.y0),
            lr: back(rect.x1, rect.y0),
        }
    }

    fn rect(self, quad: &Quad) -> Rect {
        [quad.ul, quad.ur, quad.ll, quad.lr]
            .into_iter()
            .map(|corner| self.upright(corner))
            .fold(Rect::EMPTY, |rect, (x, y)| {
                rect.union(Rect {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                })
            })
    }
}

/// What a unit may be in a formula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A run of digits, with its decimal point.
    Number,
    /// One letter: an identifier.
    Letter,
    /// The name of a function: `sin`, `lim`.
    Function,
    /// A word set in a face the page sets its formulas in.
    Word,
    /// A mathematical character that is no operator: `∞`.
    Symbol,
    /// What the operator dictionary lists.
    Operator,
    /// An operator that is a sentence's punctuation too: `, ; : . ?`.
    Punct,
    /// A delimiter that opens.
    Open,
    /// A delimiter that closes.
    Close,
    /// A delimiter that does either: `|`.
    Either,
    /// What is no part of a formula: a word, and the punctuation set against
    /// it.
    Prose,
}

impl Kind {
    /// Whether it is an operand: what an operator stands between.
    pub(super) fn is_operand(self) -> bool {
        matches!(
            self,
            Kind::Number | Kind::Letter | Kind::Function | Kind::Word | Kind::Symbol
        )
    }

    /// Whether it is a delimiter.
    pub(super) fn is_fence(self) -> bool {
        matches!(self, Kind::Open | Kind::Close | Kind::Either)
    }
}

/// A token of the page, upright.
#[derive(Clone, Debug)]
pub(super) struct Unit {
    /// The characters it is, by their places in the page's text.
    pub(super) chars: Vec<TextPosition>,
    pub(super) text: String,
    pub(super) kind: Kind,
    /// Whether it says there is mathematics here.
    pub(super) seed: bool,
    /// The style of the face it is set in, where that says one.
    pub(super) style: Option<Style>,
    /// Where its advance starts and ends.
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) ink: Rect,
    pub(super) baseline: f64,
    pub(super) size: f64,
}

impl Unit {
    /// The only character it is, where it is one.
    pub(super) fn only(&self) -> Option<char> {
        only(&self.text)
    }
}

/// A bar: a rule longer than it is thick, along the line or across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bar {
    /// Where it runs from and to.
    pub(super) from: f64,
    pub(super) to: f64,
    /// Where its middle stands across its length.
    pub(super) at: f64,
    pub(super) thick: f64,
}

/// The page's characters in one of the four ways they may stand, and its bars
/// turned with them.
#[derive(Clone, Debug)]
pub(super) struct Sheet {
    pub(super) turn: Turn,
    pub(super) units: Vec<Unit>,
    /// The bars along the line.
    pub(super) bars: Vec<Bar>,
    /// The bars across it.
    pub(super) posts: Vec<Bar>,
    /// How high the mathematical axis stands over the baseline, in ems.
    pub(super) axis: f64,
    /// What the page's document is held to: how many glyphs one formula has, and
    /// how deep its elements nest.
    pub(super) held: ReadingLimits,
}

/// The style a face's letters are drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Style {
    pub(super) leans: bool,
    pub(super) bold: bool,
}

/// What a page's font dictionaries say of a face.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stated {
    /// Its program holds a `MATH` table.
    pub(super) table: bool,
    pub(super) style: Style,
    /// It is the standard Symbol face, whose letters are the Greek ones and
    /// have no other style there.
    pub(super) symbol: bool,
}

/// The page, sorted into the ways its characters stand, without the ones of
/// the formulas the structure tree has `stated`. `faces` answers what the
/// page says of the faces its characters are set in, each by the name the
/// characters carry.
pub(super) fn sheets(
    text: &TextPage,
    boxes: &HeldBoxes,
    rules: &[TableRule],
    stated: &BTreeSet<TextPosition>,
    held: ReadingLimits,
    faces: impl FnOnce(&BTreeSet<Arc<str>>) -> BTreeMap<Arc<str>, Stated>,
) -> Vec<Sheet> {
    let mut tokens: BTreeMap<Turn, Vec<Token>> = BTreeMap::new();
    let mut standard = BTreeMap::new();
    for (block, lines) in text.blocks().iter().enumerate() {
        for (line, chars) in lines.lines.iter().enumerate() {
            if chars.wmode == WritingMode::Vertical {
                continue;
            }
            let mut writer = Writer {
                tokens: &mut tokens,
                standard: &mut standard,
                line: (block, line),
                open: None,
            };
            for (char, c) in chars.chars.iter().enumerate() {
                let at = TextPosition { block, line, char };
                if stated.contains(&at) {
                    writer.close();
                } else {
                    writer.push(at, c, boxes, chars.chars.get(char + 1));
                }
            }
            writer.close();
        }
    }
    let mut drawn: BTreeMap<Option<Arc<str>>, Face> = BTreeMap::new();
    for token in tokens.values().flatten() {
        let face = drawn.entry(token.font()).or_default();
        match token.what() {
            What::Letters if is_function(&token.text()) => {}
            What::Letters => {
                let letters = token.text().chars().count();
                face.letters += usize::from(letters == 1);
                face.words += usize::from(letters > 1);
                face.names += usize::from(letters > LONGEST_PRODUCT);
            }
            What::Styled => {
                face.letters += 1;
                face.styled |= token.text().chars().any(is_alphanumeric_symbol);
            }
            _ => {}
        }
    }
    let stated = faces(&drawn.keys().flatten().cloned().collect());
    for (name, face) in &mut drawn {
        let own = name.as_ref().and_then(|name| stated.get(name));
        face.stated = own.copied().unwrap_or_default();
    }
    tokens
        .into_iter()
        .map(|(turn, tokens)| sheet(turn, tokens, &drawn, rules, held))
        .collect()
}

/// What a page shows of a face it draws text in.
#[derive(Clone, Copy, Debug, Default)]
struct Face {
    /// How many letters set in it stand alone.
    letters: usize,
    /// How many runs of letters do not, and how many of those are longer than
    /// [`LONGEST_PRODUCT`].
    words: usize,
    names: usize,
    /// Whether it draws a letter of the Mathematical Alphanumeric Symbols, and
    /// so its plain letters for words.
    styled: bool,
    stated: Stated,
}

impl Face {
    /// Whether the page sets its formulas in it whole, their words with them:
    /// a face made for mathematics, or one that draws the letters only
    /// mathematics is written with, whose letters stand alone more often than
    /// in words. A face the page's prose is set in is a text face whatever
    /// table it carries.
    fn is_mathematical(self) -> bool {
        (self.stated.table || self.styled) && self.words <= self.letters
    }

    /// Whether the page draws the letters of its formulas in it, as the plain
    /// letters they are: an italic, or the standard Symbol face, whose letters
    /// stand alone more often than in words.
    fn has_letters(self) -> bool {
        (self.stated.style.leans || self.stated.symbol)
            && !self.is_mathematical()
            && self.names <= self.letters
    }
}

/// What a glyph is a part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// A letter of a writing system.
    Letters,
    /// A letter that is a mathematical character.
    Styled,
    Digits,
    /// Anything else, by itself.
    Other,
}

/// A character of the page, turned upright.
#[derive(Clone, Debug)]
struct Glyph {
    at: TextPosition,
    what: What,
    font: Option<Arc<str>>,
    text: String,
    /// Whether it is a character only mathematics is written with, and not one
    /// the page writes raised or lowered, which prose does too.
    evident: bool,
    /// Whether it is one character several glyphs draw: a delimiter built of
    /// parts, by what the page states over them.
    built: bool,
    from: f64,
    to: f64,
    ink: Rect,
    baseline: f64,
    size: f64,
}

impl Glyph {
    /// Whether `next` stands right after this, in either direction, on the
    /// same baseline at the same size.
    fn meets(&self, next: &Glyph, within: f64) -> bool {
        let size = self.size.max(next.size);
        (self.baseline - next.baseline).abs() <= SAME_BASELINE * size
            && (self.size - next.size).abs() <= 0.02 * size
            && ((next.from - self.to).abs() <= within * size
                || (self.from - next.to).abs() <= within * size)
    }

    fn is_mark(&self) -> bool {
        self.text.chars().all(unicode::is_mark)
    }
}

/// Characters that are one token whatever surrounds them, before the page's
/// faces are known: a word, a number, or a character by itself.
#[derive(Clone, Debug, Default)]
struct Token {
    line: (usize, usize),
    glyphs: Vec<Glyph>,
}

impl Token {
    fn what(&self) -> What {
        self.glyphs.first().map_or(What::Other, |glyph| glyph.what)
    }

    fn font(&self) -> Option<Arc<str>> {
        self.glyphs.first().and_then(|glyph| glyph.font.clone())
    }

    fn text(&self) -> String {
        self.glyphs
            .iter()
            .map(|glyph| glyph.text.as_str())
            .collect()
    }

    /// The last character that is no mark over the one before it.
    fn last(&self) -> Option<&Glyph> {
        self.glyphs.iter().rev().find(|glyph| !glyph.is_mark())
    }

    /// Each character by itself.
    fn split(self) -> impl Iterator<Item = Token> {
        let line = self.line;
        self.glyphs.into_iter().map(move |glyph| Token {
            line,
            glyphs: vec![glyph],
        })
    }
}

/// A line's characters as they are read into tokens.
struct Writer<'a> {
    tokens: &'a mut BTreeMap<Turn, Vec<Token>>,
    /// The standard face each face named so far stands for.
    standard: &'a mut BTreeMap<Arc<str>, Option<Standard14>>,
    line: (usize, usize),
    /// The token being read, and the way it stands.
    open: Option<(Turn, Token)>,
}

impl Writer<'_> {
    fn push(
        &mut self,
        at: TextPosition,
        c: &TextChar,
        boxes: &HeldBoxes,
        after: Option<&TextChar>,
    ) {
        if c.inserted || c.text.trim().is_empty() || !(c.size.is_finite() && c.size > 0.0) {
            self.close();
            return;
        }
        let Some(turn) = Turn::of(&c.quad).filter(|_| c.quad.is_finite()) else {
            self.close();
            return;
        };
        let glyph = self.glyph(turn, at, c, boxes);
        let digit = after
            .filter(|after| {
                matches!(c.text.as_str(), "." | ",")
                    && !after.text.is_empty()
                    && after.text.chars().all(is_digit)
            })
            .map(|after| self.glyph(turn, at, after, boxes));
        if let Some((_, open)) = self.open.as_mut().filter(|(standing, _)| *standing == turn) {
            let goes_on = open
                .last()
                .is_some_and(|last| match (open.what(), glyph.what) {
                    // A mark is drawn on the letter before it.
                    (What::Letters, _) if glyph.is_mark() => true,
                    (What::Letters, What::Letters) => {
                        last.font == glyph.font && last.meets(&glyph, WITHIN_TOKEN)
                    }
                    (What::Digits, What::Digits) => last.meets(&glyph, WITHIN_TOKEN),
                    // A decimal point stands between two digits, and so does the
                    // comma of a thousand, with no space after it.
                    (What::Digits, What::Other) => {
                        last.meets(&glyph, TOUCHING)
                            && digit
                                .as_ref()
                                .is_some_and(|digit| glyph.meets(digit, TOUCHING))
                    }
                    _ => false,
                });
            if goes_on {
                open.glyphs.push(glyph);
                return;
            }
        }
        self.close();
        self.open = Some((
            turn,
            Token {
                line: self.line,
                glyphs: vec![glyph],
            },
        ));
    }

    /// The token read so far ends here. The marks over a word are the word's,
    /// and those over a letter by itself stand by themselves.
    fn close(&mut self) {
        let Some((turn, token)) = self.open.take() else {
            return;
        };
        let tokens = self.tokens.entry(turn).or_default();
        if token.glyphs.iter().filter(|glyph| !glyph.is_mark()).count() > 1 {
            tokens.push(token);
        } else {
            tokens.extend(token.split());
        }
    }

    /// The character `c`, which stands as `turn` says.
    fn glyph(&mut self, turn: Turn, at: TextPosition, c: &TextChar, boxes: &HeldBoxes) -> Glyph {
        let em = turn.rect(&c.quad);
        let baseline = turn.upright(c.origin).1;
        // A character that alone stands for several glyphs is as large as all
        // of them; any other is its own glyph.
        let own = boxes.of(c);
        let whole = c
            .stated
            .filter(|_| c.text.chars().count() == 1)
            .and_then(|span| boxes.of_span(span));
        let held = whole.or(own).filter(Quad::is_finite);
        let mut ink = held.map_or(em, |quad| turn.rect(&quad));
        // A glyph's box as wide as its advance is no outline's: the page
        // embeds no face for it, and what a standard one of its name draws is
        // known. Nor is the box round several side by side that is an em high,
        // and each of them is as tall as the character they build, which one of
        // them may be by itself, of a face the page has.
        let one = c.glyph.is_some() && (whole.is_none() || whole == own);
        let level = whole.is_some() && (ink.height() - c.size).abs() <= 1e-3 * c.size;
        let is_outline = |rect: &Rect| (rect.x0, rect.x1) != (em.x0, em.x1);
        if (!one && level) || (one && !is_outline(&ink)) {
            let own = own.filter(Quad::is_finite).map(|own| turn.rect(&own));
            if let Some(glyph) = self.standard(c) {
                ink.y0 = baseline - f64::from(glyph.descent) / 1000.0 * c.size;
                ink.y1 = baseline + f64::from(glyph.ascent) / 1000.0 * c.size;
            } else if let Some(own) = own.filter(is_outline) {
                (ink.y0, ink.y1) = (own.y0, own.y1);
            }
        } else if !one && !is_outline(&ink) {
            // Nor is one round several over each other, a tall delimiter's parts.
            if let Some((foot, top)) = self.parts(c) {
                ink.y0 += (foot - EM_BOX.0) * c.size;
                ink.y1 += (top - EM_BOX.1) * c.size;
            }
        }
        // One that several draw goes on to where the last of them ends.
        let (mut from, mut to) = (em.x0, em.x1);
        if !one {
            (from, to) = (from.min(ink.x0), to.max(ink.x1));
        }
        // A character that is itself a small raised or lowered one is read as
        // the one it is, set as it is drawn.
        let script = script(&c.text);
        let (text, size, baseline) = match script {
            Some((plain, shift)) => (plain.to_string(), SMALL * c.size, baseline + shift * c.size),
            None => (mathematical(&c.text), c.size, baseline),
        };
        let what = if text.chars().all(is_digit) {
            What::Digits
        } else if text.chars().all(is_styled) {
            What::Styled
        } else if text.chars().all(is_letter) {
            What::Letters
        } else {
            What::Other
        };
        Glyph {
            at,
            what,
            font: c.font.clone(),
            evident: script.is_none() && c.text.chars().chain(text.chars()).any(is_evidence),
            built: !one,
            text,
            from,
            to,
            ink,
            baseline,
            size,
        }
    }

    /// What the standard face `c`'s stands for draws it as (9.6.2.2).
    fn standard(&mut self, c: &TextChar) -> Option<StandardGlyph> {
        self.face(c)?.glyph(only(&c.text)?)
    }

    /// How far below its baseline the lowest and above its own the highest of
    /// the parts goes that a standard face has for `c`, stretched, in ems.
    fn parts(&mut self, c: &TextChar) -> Option<(f64, f64)> {
        let face = self.face(c)?;
        let parts = pieces(only(&c.text)?).filter(|parts| parts.axis == StretchAxis::Block)?;
        let foot = face.glyph(parts.start)?.descent;
        let top = face.glyph(parts.end.unwrap_or(parts.extender))?.ascent;
        Some((-f64::from(foot) / 1000.0, f64::from(top) / 1000.0))
    }

    /// The standard face that draws `c` where the page embeds none.
    fn face(&mut self, c: &TextChar) -> Option<Standard14> {
        let name = c.font.as_ref()?;
        match self.standard.get(name) {
            Some(face) => *face,
            None => {
                let face = Standard14::from_base_font(name);
                self.standard.insert(Arc::clone(name), face);
                face
            }
        }
    }
}

/// The one character `text` is.
fn only(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
        || matches!(c, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}' | '\u{1D7CE}'..='\u{1D7FF}')
}

/// The text of a character as mathematics writes it, for the few whose glyph
/// names the Adobe Glyph List reads as another: a Greek letter as the sign
/// named for it, an angle bracket as its older twin, and the parts of a tall
/// delimiter as characters of its own private use.
pub(super) fn mathematical(text: &str) -> String {
    let mut chars = text.chars();
    let (Some(only), None) = (chars.next(), chars.next()) else {
        return text.to_owned();
    };
    let shifted = |from: char, to: char| {
        char::from_u32(u32::from(only) - u32::from(from) + u32::from(to)).unwrap_or(only)
    };
    match only {
        '\u{00B5}' => '\u{03BC}',
        '\u{2126}' => '\u{03A9}',
        '\u{2206}' => '\u{0394}',
        '\u{2329}' => '\u{27E8}',
        '\u{232A}' => '\u{27E9}',
        '\u{F8E6}' => '\u{23D0}',
        '\u{F8E7}' => '\u{23AF}',
        '\u{F8EB}'..='\u{F8ED}' => shifted('\u{F8EB}', '\u{239B}'),
        '\u{F8EE}'..='\u{F8F0}' => shifted('\u{F8EE}', '\u{23A1}'),
        '\u{F8F1}'..='\u{F8F4}' => shifted('\u{F8F1}', '\u{23A7}'),
        '\u{F8F5}' => '\u{23AE}',
        '\u{F8F6}'..='\u{F8F8}' => shifted('\u{F8F6}', '\u{239E}'),
        '\u{F8F9}'..='\u{F8FB}' => shifted('\u{F8F9}', '\u{23A4}'),
        '\u{F8FC}'..='\u{F8FE}' => shifted('\u{F8FC}', '\u{23AB}'),
        other => other,
    }
    .to_string()
}

/// What a character that is by itself a raised or a lowered one, `²` or `₀`,
/// raises or lowers, and how far.
fn script(text: &str) -> Option<(char, f64)> {
    let mut chars = text.chars();
    let (c, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    let sign = |at: u32| ['+', '\u{2212}', '=', '(', ')'].get(at as usize).copied();
    let code = u32::from(c);
    let raised = match c {
        '\u{00B9}' => Some('1'),
        '\u{00B2}' => Some('2'),
        '\u{00B3}' => Some('3'),
        '\u{2070}' | '\u{2074}'..='\u{2079}' => char::from_digit(code - 0x2070, 10),
        '\u{2071}' => Some('i'),
        '\u{207A}'..='\u{207E}' => sign(code - 0x207A),
        '\u{207F}' => Some('n'),
        _ => None,
    };
    let lowered = match c {
        '\u{2080}'..='\u{2089}' => char::from_digit(code - 0x2080, 10),
        '\u{208A}'..='\u{208E}' => sign(code - 0x208A),
        _ => None,
    };
    raised
        .map(|c| (c, RAISED))
        .or(lowered.map(|c| (c, LOWERED)))
}

/// Whether `c` is a letter of a writing system. Unicode counts some of the
/// accents that stand by themselves as letters too, the circumflex and the caron
/// among them.
fn is_letter(c: char) -> bool {
    c.is_alphabetic() && accent_side(c).is_none()
}

/// Whether `c` is a letter only mathematics is written with: one of the
/// Mathematical Alphanumeric Symbols, or one Unicode encoded before them.
fn is_styled(c: char) -> bool {
    letters::plain(c).is_some() || (u32::from(c) > 0xFF && c.is_alphabetic() && unicode::is_math(c))
}

/// Whether `c` is one of the Mathematical Alphanumeric Symbols, or the italic
/// `h` their block leaves out: a letter that is itself in the style a formula
/// sets an identifier in. A face draws the ones Unicode encoded before them,
/// `ℓ` and `ℵ`, beside plain letters too.
fn is_alphanumeric_symbol(c: char) -> bool {
    matches!(c, '\u{1D400}'..='\u{1D7FF}' | '\u{210E}')
}

/// Whether a letter by itself is one an identifier is written with.
fn is_latin_or_greek(c: char) -> bool {
    matches!(c,
        '\u{0041}'..='\u{024F}' | '\u{0370}'..='\u{03FF}' | '\u{1E00}'..='\u{1FFF}')
}

/// The names the LaTeX format sets upright as one operator (`\sin`, `\lim`).
const FUNCTIONS: [&str; 32] = [
    "Pr", "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det",
    "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max",
    "min", "sec", "sin", "sinh", "sup", "tan", "tanh",
];

pub(super) fn is_function(text: &str) -> bool {
    FUNCTIONS.binary_search(&text).is_ok()
}

/// What `text` is in a formula where the operator dictionary lists it.
/// Quotation marks, bullets and the signs prose writes for a word are left to
/// prose though the dictionary holds them, and the daggers it does not are
/// operators.
pub(super) fn operator(text: &str) -> Option<Kind> {
    if matches!(text, "," | ";" | ":" | "." | "?") {
        return Some(Kind::Punct);
    }
    if matches!(text, "\u{2020}" | "\u{2021}") {
        return Some(Kind::Operator);
    }
    if text
        .chars()
        .all(|c| matches!(c, '"' | '&' | '@' | '\u{2018}'..='\u{201F}' | '\u{2022}'))
    {
        return None;
    }
    let fence = |form| entry(text, form).is_some_and(|entry| entry.fence);
    match (fence(Form::Prefix), fence(Form::Postfix)) {
        (true, true) => Some(Kind::Either),
        (true, false) => Some(Kind::Open),
        (false, true) => Some(Kind::Close),
        (false, false) => [Form::Infix, Form::Prefix, Form::Postfix]
            .into_iter()
            .any(|form| entry(text, form).is_some())
            .then_some(Kind::Operator),
    }
}

/// Whether `c` is evidence of mathematics by itself: a mathematical character
/// outside Basic Latin and Latin-1, whose operators prose uses, that is not
/// the slash prose writes a fraction with nor one of the bullets and signs it
/// is decorated with.
fn is_evidence(c: char) -> bool {
    is_piece(c)
        || (u32::from(c) > 0xFF
            && unicode::is_math(c)
            && !matches!(c, '\u{2016}' | '\u{2044}' | '\u{25A0}'..='\u{26FF}'))
}

/// Whether the page whose text is `text` may draw a seed in some face that is
/// not made for mathematics ([`Unit::seed`]): evidence of it, a fence that may
/// be drawn by several glyphs, one stated for them or placed by none, or two of
/// a mark a tall one is built of.
pub(super) fn may_seed(text: &TextPage) -> bool {
    let mut parts = 0usize;
    let lines = text.blocks().iter().flat_map(|block| &block.lines);
    lines.flat_map(|line| &line.chars).any(|c| {
        parts += usize::from(matches!(only(&c.text), Some('|' | '\u{2016}')));
        let evident = || {
            !c.text.is_ascii()
                && (c.text.chars().any(is_evidence)
                    || mathematical(&c.text).chars().any(is_evidence))
        };
        let several = c.stated.is_some() || c.glyph.is_none();
        let fence = || several && operator(&c.text).is_some_and(Kind::is_fence);
        parts > 1 || evident() || fence()
    })
}

/// Whether `c` stands for a number, or for what is left out of a list.
fn is_quantity(c: char) -> bool {
    c.is_numeric() || c == '\u{2026}'
}

/// The parts a tall delimiter, a radical sign or a large operator is built of
/// (the Miscellaneous Technical block).
fn is_piece(c: char) -> bool {
    matches!(
        c,
        '\u{239B}'..='\u{23B3}' | '\u{23B7}' | '\u{2320}' | '\u{2321}' | '\u{23D0}'
    )
}

/// The token as what it may be in a formula, set in `face`.
fn unit(token: &Token, face: Face) -> Option<Unit> {
    let first = token.glyphs.first()?;
    let text = token.text();
    let word = face.is_mathematical() || face.has_letters();
    let kind = match token.what() {
        What::Digits => Kind::Number,
        What::Styled => Kind::Letter,
        What::Letters if token.glyphs.len() == 1 && text.chars().all(is_latin_or_greek) => {
            match text.chars().count() {
                1 => Kind::Letter,
                _ => Kind::Prose,
            }
        }
        What::Letters if is_function(&text) => Kind::Function,
        What::Letters if word => Kind::Word,
        What::Letters => Kind::Prose,
        What::Other => match operator(&text) {
            Some(kind) => kind,
            None if text.chars().all(unicode::is_mark) => Kind::Operator,
            None if text.chars().all(|c| unicode::is_math(c) || is_quantity(c)) => Kind::Symbol,
            None => Kind::Prose,
        },
    };
    let seed = token.glyphs.iter().any(|glyph| glyph.evident)
        || (first.built && kind.is_fence())
        || (face.is_mathematical()
            && face.stated.table
            && !matches!(kind, Kind::Word | Kind::Function | Kind::Prose));
    let over = |at: fn(&Glyph) -> f64, pick: fn(f64, f64) -> f64| {
        token.glyphs.iter().map(at).fold(at(first), pick)
    };
    Some(Unit {
        chars: token.glyphs.iter().map(|glyph| glyph.at).collect(),
        from: over(|glyph| glyph.from, f64::min),
        to: over(|glyph| glyph.to, f64::max),
        ink: token
            .glyphs
            .iter()
            .map(|glyph| glyph.ink)
            .fold(Rect::EMPTY, Rect::union),
        baseline: first.baseline,
        size: first.size,
        text,
        kind,
        seed,
        style: (!face.stated.symbol).then_some(face.stated.style),
    })
}

/// The units of one way characters stand.
fn sheet(
    turn: Turn,
    tokens: Vec<Token>,
    faces: &BTreeMap<Option<Arc<str>>, Face>,
    rules: &[TableRule],
    held: ReadingLimits,
) -> Sheet {
    let mut lines: Vec<(usize, usize)> = Vec::with_capacity(tokens.len());
    let mut units: Vec<Unit> = Vec::with_capacity(tokens.len());
    for token in tokens {
        let face = faces.get(&token.font()).copied().unwrap_or_default();
        let line = token.line;
        let product = token.what() == What::Letters
            && face.has_letters()
            && !is_function(&token.text())
            && token
                .text()
                .chars()
                .filter(|c| !unicode::is_mark(*c))
                .count()
                <= LONGEST_PRODUCT;
        let mut add = |token: &Token| {
            if let Some(unit) = unit(token, face) {
                lines.push(line);
                units.push(unit);
            }
        };
        if product {
            token.split().for_each(|token| add(&token));
        } else {
            add(&token);
        }
    }
    // The letter of a scale of temperature is a word.
    for at in 1..units.len() {
        let (sign, letter) = (&units[at - 1], &units[at]);
        if sign.text == "\u{00B0}"
            && letter.kind == Kind::Letter
            && lines[at - 1] == lines[at]
            && (letter.from - sign.to).abs() <= WITHIN_TOKEN * letter.size
        {
            units[at].kind = Kind::Prose;
        }
    }
    // A mark or a number set against a word is the word's: the bracket of
    // `(see`, the hyphen of `𝑛-th`, the `2` of `2nd`.
    let touching: Vec<bool> = units
        .iter()
        .enumerate()
        .map(|(at, unit)| {
            let beside = |other: Option<usize>| {
                other.is_some_and(|other| {
                    let word = &units[other];
                    let size = unit.size.max(word.size);
                    lines[other] == lines[at]
                        && word.kind == Kind::Prose
                        && (word.baseline - unit.baseline).abs() <= SAME_BASELINE * size
                        && ((word.from - unit.to).abs() <= TOUCHING * size
                            || (unit.from - word.to).abs() <= TOUCHING * size)
                })
            };
            !unit.seed
                && !matches!(unit.kind, Kind::Letter | Kind::Function | Kind::Word)
                && (beside(at.checked_sub(1)) || beside(Some(at + 1).filter(|i| *i < units.len())))
        })
        .collect();
    let apart: Vec<bool> = units
        .iter()
        .enumerate()
        .map(|(at, unit)| {
            unit.kind == Kind::Punct
                && at.checked_sub(1).is_some_and(|before| {
                    lines[before] == lines[at] && unit.from - units[before].to > APART * unit.size
                })
        })
        .collect();
    for (at, unit) in units.iter_mut().enumerate() {
        if touching[at] {
            unit.kind = Kind::Prose;
        } else if apart[at] {
            unit.kind = Kind::Operator;
        }
    }
    built(&mut units);
    let axis = axis(&units);
    let (mut bars, mut posts) = (Vec::new(), Vec::new());
    for rule in rules {
        let ends = if rule.horizontal {
            [(rule.from, rule.at), (rule.to, rule.at)]
        } else {
            [(rule.at, rule.from), (rule.at, rule.to)]
        };
        let [a, b] = ends.map(|end| turn.upright(end));
        if rule.to - rule.from <= rule.width {
            continue;
        }
        if (a.1 - b.1).abs() <= (a.0 - b.0).abs() {
            bars.push(Bar {
                from: a.0.min(b.0),
                to: a.0.max(b.0),
                at: a.1,
                thick: rule.width,
            });
        } else {
            posts.push(Bar {
                from: a.1.min(b.1),
                to: a.1.max(b.1),
                at: a.0,
                thick: rule.width,
            });
        }
    }
    Sheet {
        turn,
        units,
        bars,
        posts,
        axis,
        held,
    }
}

/// How high the page's operators stand the mathematical axis over the
/// baseline, in ems: the middle of the ink of a plus, a minus or an equals
/// sign, which are centred on it; a quarter of an em where the page draws
/// none.
fn axis(units: &[Unit]) -> f64 {
    let mut found: Vec<f64> = units
        .iter()
        .filter(|unit| {
            matches!(unit.text.as_str(), "+" | "=" | "\u{2212}" | "\u{00B1}")
                && unit.ink.height() < 0.9 * unit.size
        })
        .map(|unit| (unit.ink.mid_y() - unit.baseline) / unit.size)
        .filter(|height| (0.15..0.4).contains(height))
        .collect();
    crate::sort::by(&mut found, f64::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.25)
}

/// Reads the parts of a tall character, stacked on one vertical, as the
/// character they build.
fn built(units: &mut Vec<Unit>) {
    let stacks = |unit: &Unit| {
        unit.only()
            .is_some_and(|c| is_piece(c) || matches!(c, '|' | '\u{2016}' | '\u{2223}' | '\u{2225}'))
            && unit.kind != Kind::Prose
    };
    let mut parts: Vec<usize> = (0..units.len()).filter(|at| stacks(&units[*at])).collect();
    if parts.len() < 2 {
        return;
    }
    crate::sort::by(&mut parts, |a, b| {
        let (a, b) = (&units[*a], &units[*b]);
        a.from
            .total_cmp(&b.from)
            .then(b.ink.y1.total_cmp(&a.ink.y1))
    });
    // The stacks standing, each its parts from the top, and the last few of
    // them: what starts further left than a part's own width holds no more.
    let mut open: Vec<Vec<usize>> = Vec::new();
    let mut gone = vec![false; units.len()];
    for at in parts {
        let part = &units[at];
        let reach = part.size;
        // Parts meet, or lap over one another so that no seam shows.
        let below = open.iter_mut().rev().take(8).find(|stack| {
            stack.last().is_some_and(|last| {
                let last = &units[*last];
                let lap = part.ink.y1 - last.ink.y0;
                last.ink.shared_x(part.ink) > 0.0
                    && (last.from - part.from).abs() <= 0.1 * reach
                    && lap >= -0.12 * reach
                    && lap <= 0.6 * last.ink.height().min(part.ink.height())
                    && last.ink.y0 > part.ink.y0
            })
        });
        match below {
            Some(stack) => stack.push(at),
            None => open.push(vec![at]),
        }
    }
    for stack in open {
        let whole = character(stack.iter().filter_map(|at| units[*at].only()));
        let (Some(first), Some(whole)) = (stack.first().copied(), whole) else {
            continue;
        };
        if stack.len() < 2 && !units[first].only().is_some_and(is_piece) {
            continue;
        }
        let rest: Vec<Unit> = stack[1..].iter().map(|at| units[*at].clone()).collect();
        for at in &stack[1..] {
            gone[*at] = true;
        }
        let unit = &mut units[first];
        for part in rest {
            unit.chars.extend(part.chars);
            unit.from = unit.from.min(part.from);
            unit.to = unit.to.max(part.to);
            unit.ink = unit.ink.union(part.ink);
        }
        unit.text = whole.to_string();
        unit.kind = operator(&unit.text).unwrap_or(Kind::Operator);
        unit.seed = true;
    }
    let mut gone = gone.into_iter();
    units.retain(|_| !gone.next().unwrap_or(false));
}

/// The character a stack of parts builds, from the parts in it.
fn character(parts: impl Iterator<Item = char>) -> Option<char> {
    let parts: BTreeSet<char> = parts.collect();
    let has = |c: char| parts.contains(&c);
    let any = |range: std::ops::RangeInclusive<char>| parts.range(range).next().is_some();
    if any('\u{239B}'..='\u{239D}') {
        Some('(')
    } else if any('\u{239E}'..='\u{23A0}') {
        Some(')')
    } else if any('\u{23A1}'..='\u{23A3}') {
        Some(match (has('\u{23A1}'), has('\u{23A3}')) {
            (true, false) => '\u{2308}',
            (false, true) => '\u{230A}',
            _ => '[',
        })
    } else if any('\u{23A4}'..='\u{23A6}') {
        Some(match (has('\u{23A4}'), has('\u{23A6}')) {
            (true, false) => '\u{2309}',
            (false, true) => '\u{230B}',
            _ => ']',
        })
    } else if has('\u{23B7}') {
        Some('\u{221A}')
    } else if has('\u{23A8}') || (has('\u{23A7}') && has('\u{23A9}')) {
        Some('{')
    } else if has('\u{23AC}') || (has('\u{23AB}') && has('\u{23AD}')) {
        Some('}')
    } else if has('\u{23A7}') && has('\u{23AD}') {
        Some('\u{23B0}')
    } else if has('\u{23AB}') && has('\u{23A9}') {
        Some('\u{23B1}')
    } else if any('\u{23B2}'..='\u{23B3}') {
        Some('\u{2211}')
    } else if has('\u{2320}') || has('\u{2321}') || has('\u{23AE}') {
        Some('\u{222B}')
    } else if has('\u{2016}') || has('\u{2225}') {
        Some('\u{2016}')
    } else if has('|') || has('\u{2223}') || has('\u{23D0}') {
        Some('|')
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name is looked for by halves, so they stand in order.
    #[test]
    fn the_function_names_are_in_order() {
        assert!(FUNCTIONS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(is_function("sin") && is_function("limsup") && !is_function("sine"));
    }

    /// A box turned upright and back is where it was, whichever quarter it
    /// stands at; text at another angle and mirrored text have no quarter.
    #[test]
    fn a_quarter_turn_is_undone() {
        // The em box of a character advancing along `(a, b)`.
        let along = |a: f64, b: f64| Quad {
            ll: (100.0, 50.0),
            lr: (100.0 + 6.0 * a, 50.0 + 6.0 * b),
            ul: (100.0 - 10.0 * b, 50.0 + 10.0 * a),
            ur: (100.0 + 6.0 * a - 10.0 * b, 50.0 + 6.0 * b + 10.0 * a),
        };
        for (quarter, (a, b)) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
            .into_iter()
            .enumerate()
        {
            let quad = along(a, b);
            let turn = Turn::of(&quad).expect("a quarter");
            assert_eq!(usize::from(turn.0), quarter);
            let upright = turn.rect(&quad);
            assert_eq!(upright.x1 - upright.x0, 6.0);
            assert_eq!(upright.height(), 10.0);
            assert_eq!(turn.on_page(upright), quad);
        }
        assert_eq!(Turn::of(&along(0.8, 0.6)), None);
        let mirrored = Quad {
            ll: (6.0, 0.0),
            lr: (0.0, 0.0),
            ul: (6.0, 10.0),
            ur: (0.0, 10.0),
        };
        assert_eq!(Turn::of(&mirrored), None);
    }

    /// Unicode names each part of a tall delimiter, and the parts in a stack
    /// say which it is; the Adobe Glyph List's private characters are the same
    /// parts.
    #[test]
    fn the_parts_in_a_stack_say_what_they_build() {
        for (parts, whole) in [
            ("\u{239B}\u{239C}\u{239D}", '('),
            ("\u{239E}\u{239F}\u{23A0}", ')'),
            ("\u{23A1}\u{23A2}\u{23A3}", '['),
            ("\u{23A4}\u{23A5}\u{23A6}", ']'),
            ("\u{23A1}\u{23A2}", '\u{2308}'),
            ("\u{23A2}\u{23A3}", '\u{230A}'),
            ("\u{23A4}\u{23A5}", '\u{2309}'),
            ("\u{23A5}\u{23A6}", '\u{230B}'),
            ("\u{23A7}\u{23AA}\u{23A8}\u{23AA}\u{23A9}", '{'),
            ("\u{23AB}\u{23AA}\u{23AC}\u{23AA}\u{23AD}", '}'),
            ("\u{2320}\u{23AE}\u{2321}", '\u{222B}'),
            ("\u{23B7}\u{23D0}", '\u{221A}'),
            ("||", '|'),
            ("\u{2016}\u{2016}", '\u{2016}'),
        ] {
            assert_eq!(character(parts.chars()), Some(whole), "{parts}");
        }
        assert_eq!(character("x".chars()), None);
        for (private, part) in [
            ('\u{F8EB}', '\u{239B}'),
            ('\u{F8ED}', '\u{239D}'),
            ('\u{F8F0}', '\u{23A3}'),
            ('\u{F8F2}', '\u{23A8}'),
            ('\u{F8F4}', '\u{23AA}'),
            ('\u{F8F5}', '\u{23AE}'),
            ('\u{F8F8}', '\u{23A0}'),
            ('\u{F8FB}', '\u{23A6}'),
            ('\u{F8FE}', '\u{23AD}'),
        ] {
            assert_eq!(mathematical(&private.to_string()), part.to_string());
        }
        assert_eq!(mathematical("ab"), "ab");
    }

    /// `²` is a two that is raised and `₋` a minus that is lowered; a letter
    /// is neither.
    #[test]
    fn a_raised_or_a_lowered_character_is_the_one_it_is() {
        for (text, plain, shift) in [
            ("\u{00B2}", '2', RAISED),
            ("\u{2070}", '0', RAISED),
            ("\u{2079}", '9', RAISED),
            ("\u{207B}", '\u{2212}', RAISED),
            ("\u{207F}", 'n', RAISED),
            ("\u{2080}", '0', LOWERED),
            ("\u{208B}", '\u{2212}', LOWERED),
        ] {
            assert_eq!(script(text), Some((plain, shift)), "{text}");
        }
        assert_eq!(script("x"), None);
        assert_eq!(script("\u{00B2}\u{00B3}"), None);
    }

    /// What a mark may be in a formula, and which of them say there is one:
    /// a sentence quotes, lists and adds as well.
    #[test]
    fn a_sentences_marks_are_told_from_a_formulas() {
        for (text, kind) in [
            ("=", Some(Kind::Operator)),
            ("+", Some(Kind::Operator)),
            ("!", Some(Kind::Operator)),
            (",", Some(Kind::Punct)),
            ("?", Some(Kind::Punct)),
            ("(", Some(Kind::Open)),
            ("\u{27E9}", Some(Kind::Close)),
            ("|", Some(Kind::Either)),
            ("\"", None),
            ("\u{2019}", None),
            ("\u{2022}", None),
            ("&", None),
        ] {
            assert_eq!(operator(text), kind, "{text}");
        }
        for c in [
            '\u{2211}',
            '\u{2264}',
            '\u{221E}',
            '\u{2212}',
            '\u{1D465}',
            '\u{239B}',
        ] {
            assert!(is_evidence(c), "{c}");
        }
        for c in [
            '=', '(', '\u{00D7}', '\u{00B1}', '\u{2016}', '\u{2044}', '\u{25A0}', 'x',
        ] {
            assert!(!is_evidence(c), "{c}");
        }
    }
}
