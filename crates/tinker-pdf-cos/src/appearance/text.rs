//! Text in an appearance: the font a `/DA` names, the bytes that font draws
//! each character with, and the lines a box breaks it into.

use crate::object::Object;
use crate::resolve::Resolve;
use tinker_pdf_unicode::grapheme::Units;
use tinker_pdf_unicode::uax14::{self, Opportunity, Tailoring};
use tinker_pdf_unicode::unicode::{line_break_class, Class};

use super::entries::sane;

/// What a `/DA` string says (12.7.3.3): the font resource's name, its size
/// (zero asks for one to be chosen), and the colour its `g`, `rg` or `k`
/// sets, black when it sets none this reads.
///
/// Only those three are taken. The rest of the string is not replayed into
/// the appearance: it is the producer's text, and an operator in it — a `Q`,
/// an `ET` — would unbalance the stream it was copied into.
///
/// The string is read with this crate's own lexer (7.2), because it is a
/// fragment of a content stream: a name is `#`-decoded — `/F#281` is the font
/// `/DR` holds as `F(1` — and ends at a delimiter, and a number is 7.3.3's.
/// A string that needs any leniency to lex — an exponent, an unterminated
/// string, a stray delimiter — is not read at all, since what it names is
/// then a guess.
pub(super) struct DefaultAppearance {
    /// The font's resource name, decoded.
    pub(super) font: Vec<u8>,
    pub(super) size: f64,
    pub(super) color: [f64; 3],
}

pub(super) fn default_appearance(da: &[u8]) -> Option<DefaultAppearance> {
    use crate::lexer::{is_delimiter, Lexer, TokenKind};

    /// What an operator is handed: a number, a name, or something else.
    enum Operand {
        Number(f64),
        Name(Vec<u8>),
        Other,
    }
    let mut sink = crate::warn::WarningSink::new();
    let mut lexer = Lexer::new(da);
    let mut operands: Vec<Operand> = Vec::new();
    let mut font = None;
    let mut color = [0.0, 0.0, 0.0];
    loop {
        let token = lexer.next_token(&mut sink);
        let operator = match token.kind {
            TokenKind::Eof => break,
            TokenKind::Int(v) => {
                operands.push(Operand::Number(v as f64));
                continue;
            }
            TokenKind::Real(v) => {
                operands.push(Operand::Number(v));
                continue;
            }
            TokenKind::Name(name) => {
                operands.push(Operand::Name(name));
                continue;
            }
            TokenKind::Unknown => {
                let start = usize::try_from(token.start).ok()?;
                let end = usize::try_from(token.end).ok()?;
                let bytes = da.get(start..end)?;
                if bytes.first().is_none_or(|b| is_delimiter(*b)) {
                    return None;
                }
                bytes
            }
            _ => {
                operands.push(Operand::Other);
                continue;
            }
        };
        // A number past Annex C's real is not one an operator is handed,
        // and what it would have set is a guess.
        if operands
            .iter()
            .any(|operand| matches!(operand, Operand::Number(v) if !sane(*v)))
        {
            return None;
        }
        // The last `n` operands, as numbers.
        let numbers = |n: usize| -> Option<Vec<f64>> {
            let start = operands.len().checked_sub(n)?;
            operands
                .get(start..)?
                .iter()
                .map(|operand| match operand {
                    Operand::Number(v) if sane(*v) => Some(*v),
                    _ => None,
                })
                .collect()
        };
        match operator {
            b"Tf" => {
                if let [.., Operand::Name(name), Operand::Number(size)] = operands.as_slice() {
                    // 12.7.3.3 gives a size of zero a meaning, auto-sizing,
                    // and a negative one none: read as zero it would be a
                    // size the producer did not ask for.
                    if !sane(*size) || *size < 0.0 {
                        return None;
                    }
                    font = Some((name.clone(), *size));
                }
            }
            b"g" => {
                if let Some(&[g]) = numbers(1).as_deref() {
                    color = [g, g, g];
                }
            }
            b"rg" => {
                if let Some(&[r, g, b]) = numbers(3).as_deref() {
                    color = [r, g, b];
                }
            }
            b"k" => {
                if let Some(&[c, m, y, k]) = numbers(4).as_deref() {
                    color = [
                        (1.0 - c) * (1.0 - k),
                        (1.0 - m) * (1.0 - k),
                        (1.0 - y) * (1.0 - k),
                    ];
                }
            }
            _ => {}
        }
        operands.clear();
    }
    if !sink.is_empty() {
        return None;
    }
    let (font, size) = font?;
    Some(DefaultAppearance {
        font,
        size,
        color: color.map(|c| c.clamp(0.0, 1.0)),
    })
}

/// The font a `/DA` names, from the interactive form's `/DR` (12.7.3.3):
/// the entry as `/DR` holds it — a reference, or a dictionary written
/// inline — for the appearance's own `/Resources`, and the font as read.
///
/// Only a simple font with a byte per glyph — Type 1 or TrueType — is taken,
/// because a character is written here as one byte, the way a field's value
/// is (`fill::escape`); a composite or Type 3 font is refused.
pub(super) fn form_font(doc: &dyn Resolve, name: &[u8]) -> Option<(Object, crate::font::Font)> {
    let form = crate::form::acro_form_in(doc)?;
    let resources = doc.resolve_key(&form, doc.intern(b"DR"));
    let fonts = doc.resolve_key(resources.as_dict()?, doc.intern(b"Font"));
    let entry = fonts.as_dict()?.get(doc.intern(name))?.clone();
    let dict = doc.resolve(&entry).as_dict()?.clone();
    let font = crate::font::read_in(doc, &dict);
    let simple = matches!(
        font.kind(),
        crate::font::FontKind::Type1 | crate::font::FontKind::TrueType
    );
    simple.then_some((entry, font))
}

/// Breaks text into the lines a box `width` wide holds (12.7.3.3's multiline
/// layout), handing each to `each` in order until it returns `false`.
///
/// A line ends where UAX #14 says one must — at each mandatory break the text
/// holds, a line feed, a carriage return and the line feed after it, a next
/// line, a line or paragraph separator, a vertical tab or a form feed
/// ([`is_line_break`]) — and otherwise at the last opportunity it allows that
/// fits: after a space, after a hyphen, between two ideographs, by the
/// untailored algorithm ([`Tailoring::UAX14`]), since an annotation has no
/// `line-break` to tailor it by. A word wider than the box is broken where
/// no opportunity is, between two of its typographic character units
/// (UAX #29's extended grapheme clusters, a mark never starting one), as many
/// as fit and at least one; and an opportunity inside a unit is no break at
/// all. So a letter keeps its marks, a Hangul syllable its jamo, an emoji its
/// modifier and the rest of its ZWJ sequence, and a flag both its halves,
/// however narrow the box. `advance` is a character's width at the size
/// being laid out.
///
/// The spaces a line is broken at are not part of either line, so a line set
/// against the right of the box ends at its last character.
///
/// Lines are handed over one at a time rather than collected, so what a
/// caller that stops early has paid for is the lines it took: a box narrower
/// than a glyph makes a line of every character, and `/Contents` can be as
/// long as a string in the file. Each line's opportunities are decided over
/// as long a start of its paragraph as the line reaches ([`Opportunities`]),
/// and its units are walked from its own start, so the text read is about the
/// text the lines took.
pub(super) fn wrap(
    text: &str,
    advance: impl Fn(char) -> f64,
    width: f64,
    mut each: impl FnMut(&str) -> bool,
) {
    for paragraph in paragraphs(text) {
        let mut breaks = Opportunities::new(paragraph);
        let mut start = 0usize;
        loop {
            let end = line_end(paragraph, start, &advance, width, &mut breaks);
            let line = paragraph.get(start..end).unwrap_or("");
            if !each(line.trim_end_matches(' ')) {
                return;
            }
            if end >= paragraph.len() {
                break;
            }
            start = end;
        }
    }
}

/// Whether `c` is a mandatory line break, UAX #14's `BK`, `CR`, `LF` or `NL`
/// (LB4, LB5): a line ends after it, and it is not drawn.
pub(super) fn is_line_break(c: char) -> bool {
    matches!(
        line_break_class(c),
        Class::BK | Class::CR | Class::LF | Class::NL
    )
}

/// The text between `text`'s mandatory breaks, in order, a carriage return
/// and the line feed after it one break, and the text after the last break
/// the last, even where it is empty: a trailing line feed leaves an empty
/// last line, as two in a row leave an empty one between.
pub(super) fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        match current.char_indices().find(|&(_, c)| is_line_break(c)) {
            Some((at, c)) => {
                let after = at + c.len_utf8();
                let after = if c == '\r' && current[after..].starts_with('\n') {
                    after + 1
                } else {
                    after
                };
                rest = current.get(after..);
                current.get(..at)
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

/// Where the line that starts at byte `start` of `paragraph` ends: at the last
/// UAX #14 opportunity that is a unit boundary at or before the first
/// character, a space excepted, whose end passes `width` — spaces at a line's
/// end hang past the box — or, where none is, after as many of the line's
/// units as fit before that character and at least one; and at the
/// paragraph's end where nothing passes. `start` is itself a unit boundary, so
/// the units are walked from it.
pub(super) fn line_end(
    paragraph: &str,
    start: usize,
    advance: &impl Fn(char) -> f64,
    width: f64,
    breaks: &mut Opportunities<'_>,
) -> usize {
    let rest = paragraph.get(start..).unwrap_or("");
    let mut used = 0.0;
    let mut over = None;
    for (offset, c) in rest.char_indices() {
        used += advance(c);
        if c != ' ' && used > width {
            over = Some(start + offset);
            break;
        }
    }
    let Some(over) = over else {
        return paragraph.len();
    };
    // The unit boundaries after the line's start up to that character, and
    // the first past it, for a first unit wider than the box.
    let mut within = Vec::new();
    let mut past = None;
    for at in Units::of(rest).skip(1).map(|at| start + at) {
        if at <= over {
            within.push(at);
        } else {
            past = Some(at);
            break;
        }
    }
    if over > start {
        breaks.reach(over);
        let known = &breaks.known;
        let last = known.partition_point(|opportunity| opportunity.at <= over);
        let found = known
            .get(..last)
            .unwrap_or(&[])
            .iter()
            .rev()
            .map(|opportunity| opportunity.at)
            .take_while(|&at| at > start)
            .find(|at| within.binary_search(at).is_ok());
        if let Some(at) = found {
            return at;
        }
    }
    within.last().copied().or(past).unwrap_or(paragraph.len())
}

/// UAX #14's opportunities over a paragraph, decided over as long a start of
/// it as anything has asked about ([`uax14::decided`]).
pub(super) struct Opportunities<'t> {
    pub(super) paragraph: &'t str,
    /// Every opportunity at or before `to`, in order.
    pub(super) known: Vec<Opportunity>,
    pub(super) to: usize,
    /// How long a start of the paragraph `known` was decided over.
    pub(super) read: usize,
}

impl<'t> Opportunities<'t> {
    pub(super) fn new(paragraph: &'t str) -> Opportunities<'t> {
        Opportunities {
            paragraph,
            known: Vec::new(),
            to: 0,
            read: 0,
        }
    }

    /// Decides every opportunity at or before byte `at`, each time over a
    /// start of the paragraph at least twice as long as the last, so all the
    /// asking costs about as much as the longest start asked about.
    pub(super) fn reach(&mut self, at: usize) {
        let length = self.paragraph.len();
        while self.to < at && self.read < length {
            let mut next = at
                .saturating_add(64)
                .max(self.read.saturating_mul(2))
                .min(length);
            while !self.paragraph.is_char_boundary(next) {
                next += 1;
            }
            let prefix = self.paragraph.get(..next).unwrap_or("");
            let (known, to) = uax14::decided(prefix, Tailoring::UAX14, next == length);
            self.known = known;
            self.to = to;
            self.read = next;
        }
    }
}

/// The byte a simple font draws each character with (9.6.6): the lowest code
/// whose glyph its encoding — and its `/ToUnicode`, where it has one — says
/// is that character ([`crate::font::Font::char_drawn_by`]). Empty for a
/// symbolic font.
pub(super) fn codes_of(font: &crate::font::Font) -> std::collections::HashMap<char, u8> {
    let mut codes = std::collections::HashMap::new();
    for code in (0..=255u8).rev() {
        if let Some(c) = font.char_drawn_by(code) {
            codes.insert(c, code);
        }
    }
    codes
}

/// Writes `line` as a literal string (7.3.4.2) of the bytes `codes` gives
/// its characters, and shows it. Every character has one: [`free_text`]
/// refuses the annotation before anything is drawn otherwise.
pub(super) fn shown_string(
    out: &mut Vec<u8>,
    line: &str,
    codes: &std::collections::HashMap<char, u8>,
) {
    out.push(b'(');
    for code in line.chars().filter_map(|c| codes.get(&c)) {
        match code {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(*code);
            }
            // A bare carriage return in a literal string is read back as a
            // line feed.
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(*code),
        }
    }
    out.extend_from_slice(b") Tj\n");
}
