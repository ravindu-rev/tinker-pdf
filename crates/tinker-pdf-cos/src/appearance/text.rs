//! Text in an appearance: what a `/DA` says, the lines a box breaks text into, and
//! writing them. The fonts it is set in are `typeface`'s.

use std::ops::Range;

use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;
use tinker_pdf_unicode::grapheme::Units;
use tinker_pdf_unicode::uax14::{self, Opportunity, Tailoring};
use tinker_pdf_unicode::unicode::{line_break_class, Class};

use super::entries::{sane, Malformed};
use super::paint::op;
use super::typeface::{form_font, Line, Typeface};

/// How far below the top of a box its first baseline is, in sizes.
pub(crate) const RISE: f64 = 0.85;
/// How far one baseline is below the last, in sizes.
pub(crate) const LEADING: f64 = 1.15;
/// How far below the last baseline a line's descenders reach, in sizes.
pub(super) const FALL: f64 = 0.25;
/// How high a capital stands, in sizes: what centres one line in a bar.
pub(crate) const CAPITAL: f64 = 0.72;
/// The sizes a text is tried at that is to be as large as it fits its box, down to one at
/// which it is set whether it does or not.
pub(super) const SIZES: [f64; 9] = [12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0];

/// How high `count` lines set at a size of one are, from the top of the first
/// to the foot of the last.
pub(super) fn height_of(count: usize) -> f64 {
    RISE + LEADING * (count as f64 - 1.0) + FALL
}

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

impl DefaultAppearance {
    /// What rich text is set over where no `/DA` is beside it: twelve points of black.
    pub(super) fn unsaid() -> Self {
        Self {
            font: b"Helv".to_vec(),
            size: 12.0,
            color: [0.0; 3],
        }
    }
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

/// What a look's text is set in (`docs/design/annotation-looks.md`, Text).
pub(super) struct Style<'d> {
    pub(super) face: Typeface<'d>,
    /// The size the annotation's `/DA` sets, zero where it leaves one to be
    /// chosen and where there is none.
    pub(super) size: f64,
    /// The colour the annotation's `/DA` sets, or `None` where it has none.
    pub(super) color: Option<[f64; 3]>,
}

/// The style of a look's text: `annotation`'s `/DA`, or the face alone of the
/// interactive form's own where it has none (12.7.2), and Helvetica where
/// neither names a font. The form's size and colour are for its fields, whose
/// boxes and grounds the look does not have.
///
/// `None` for a `/DA` of the annotation's that is not one ([`Malformed`]).
pub(super) fn style_of<'d>(doc: &'d dyn Resolve, annotation: &Dict) -> Option<Style<'d>> {
    let key = doc.intern(b"DA");
    let own = doc.resolve_key(annotation, key);
    let own = if own.is_null() {
        None
    } else {
        Some(default_appearance(&own.as_string()?.bytes)?)
    };
    let named = match &own {
        Some(da) => Some(da.font.clone()),
        // One of the form's that does not read, or names a font its `/DR` does
        // not hold, is not the annotation's to be judged by: it names nothing.
        None => crate::form::acro_form_in(doc)
            .and_then(|form| doc.resolve_key(&form, key).as_string().cloned())
            .and_then(|da| default_appearance(&da.bytes))
            .map(|da| da.font)
            .filter(|name| form_font(doc, name).is_some()),
    };
    Some(Style {
        face: Typeface::of(doc, named.as_deref(), annotation),
        size: own.as_ref().map_or(0.0, |da| da.size),
        color: own.map(|da| da.color),
    })
}

/// Which side of its box a line keeps to: 12.7.3.3's `/Q`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quadding {
    Left,
    Centred,
    Right,
}

impl Quadding {
    /// An annotation's `/Q`, the left where it has none; [`Malformed`] for
    /// anything but 0, 1 or 2.
    pub(super) fn of(doc: &dyn Resolve, annotation: &Dict) -> Result<Self, Malformed> {
        match doc.resolve_key(annotation, doc.intern(b"Q")).as_ref() {
            Object::Null | Object::Int(0) => Ok(Self::Left),
            Object::Int(1) => Ok(Self::Centred),
            Object::Int(2) => Ok(Self::Right),
            _ => Err(Malformed),
        }
    }
}

/// Lines of text at one size and in one colour, against one side of their box.
pub(super) struct Setting<'f, 'd> {
    pub(super) face: &'f Typeface<'d>,
    pub(super) size: f64,
    pub(super) color: [f64; 3],
    pub(super) quadding: Quadding,
}

impl Setting<'_, '_> {
    /// Writes a text object of the lines `lines` hands over, each below the
    /// last from the top of `frame`: the first baseline [`RISE`] of the size
    /// down, and each [`LEADING`] of it below the one before. In columns
    /// ([`Typeface::columns`]) each is left of the last from the right of
    /// `frame`, [`LEADING`] of the size wide, its middle down its own middle, and
    /// the quadding is down it.
    ///
    /// A line that begins past the end of `frame` is not written, and no more are
    /// asked for, so none of what follows is laid out; and an appearance longer than
    /// any stream this crate decodes is not one its own reader could draw
    /// (`MAX_DECODED_STREAM`).
    pub(super) fn write(
        &self,
        out: &mut Vec<u8>,
        frame: Rect,
        lines: impl FnOnce(&mut dyn FnMut(&Line<'_>) -> bool),
    ) {
        let size = self.size;
        let leading = size * LEADING;
        let columns = self.face.columns();
        let mut selected = Vec::new();
        let begin = |out: &mut Vec<u8>, line: Option<&Line<'_>>, selected: &mut Vec<u8>| {
            out.extend_from_slice(b"BT\n");
            self.face.begin(out, line, size, selected);
            op(out, &self.color, b"rg");
            // The leading is said once, and each line after the first moves by
            // it (`T*`) and by how far its start is from the last one's — so a
            // line costs its text and at most one more number, rather than the
            // whole matrix again.
            if !columns {
                op(out, &[leading], b"TL");
            }
        };
        let mut index = 0usize;
        let mut previous: Option<f64> = None;
        lines(&mut |line: &Line<'_>| {
            let across = index as f64 * leading;
            let (room, past) = if columns {
                (frame.y1 - frame.y0, frame.x1 - across < frame.x0)
            } else {
                let y = frame.y1 - size * RISE - across;
                (frame.x1 - frame.x0, y + size < frame.y0)
            };
            if past || out.len() > crate::limits::MAX_DECODED_STREAM {
                return false;
            }
            if index == 0 {
                begin(out, Some(line), &mut selected);
            }
            index += 1;
            let along = match self.quadding {
                Quadding::Centred => (room - line.length) / 2.0,
                Quadding::Right => room - line.length,
                Quadding::Left => 0.0,
            };
            let mut top = (0.0, 0.0);
            if columns {
                top = (frame.x1 - across - leading / 2.0, frame.y1 - along);
            } else {
                let y = frame.y1 - size * RISE - across;
                let x = match self.quadding {
                    // The right less the line, not the left and what is left over:
                    // the two differ in the last digit.
                    Quadding::Right => frame.x1 - line.length,
                    _ => frame.x0 + along,
                };
                match previous {
                    None => op(out, &[1.0, 0.0, 0.0, 1.0, x, y], b"Tm"),
                    Some(last) if (x - last).abs() < 1e-9 => out.extend_from_slice(b"T*\n"),
                    Some(last) => {
                        op(out, &[x - last, 0.0], b"Td");
                        out.extend_from_slice(b"T*\n");
                    }
                }
                previous = Some(x);
            }
            self.face.show(out, line, size, top, &mut selected);
            true
        });
        if index == 0 {
            begin(out, None, &mut selected);
        }
        out.extend_from_slice(b"ET\n");
    }
}

/// The size text is set at in a box `height` high: `asked`, or, where that is
/// zero (12.7.3.3), the largest whole size from twelve down to four at which
/// every line fits, and four where none does. `lines` hands over the lines a
/// size breaks the text into.
///
/// Lines fit when the last one's descenders are inside the box; the count
/// stops at the first line that is not.
pub(super) fn size_for(
    asked: f64,
    height: f64,
    lines: impl Fn(f64, &mut dyn FnMut(&Line<'_>) -> bool),
) -> f64 {
    if asked > 0.0 {
        return asked;
    }
    let fits = |size: f64| {
        let (mut count, mut fits) = (0usize, true);
        lines(size, &mut |_| {
            count += 1;
            fits = size * height_of(count) <= height;
            fits
        });
        fits
    };
    let [.., last] = SIZES;
    let mut sizes = SIZES.into_iter();
    sizes.find(|size| fits(*size)).unwrap_or(last)
}

/// Whether `text` holds a character that is neither a space nor a line break:
/// with none, no line of it shows anything.
pub(super) fn has_words(text: &str) -> bool {
    text.chars().any(|c| c != ' ' && !is_line_break(c))
}

/// `text`'s own lines without the spaces at their ends, from the first that has
/// words to the last: a blank line at the head or the foot would push the others
/// off the middle of what they are centred on.
pub(super) fn block_of(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = paragraphs(text)
        .map(|line| line.trim_matches(' '))
        .collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    let blank = lines.iter().take_while(|line| line.is_empty()).count();
    lines.drain(..blank);
    lines
}

/// How far the characters of a paragraph take the line they are on.
pub(crate) trait Measure {
    /// How far `c`, at byte `at` of the paragraph, does.
    fn advance(&mut self, at: usize, c: char) -> f64;

    /// How long a line of its own `line` is, where that can be more than its
    /// characters say: a letter joined to the next in the paragraph is not joined to
    /// it from the end of a line.
    fn length(&mut self, _line: Range<usize>) -> Option<f64> {
        None
    }
}

impl<F: FnMut(usize, char) -> f64> Measure for F {
    fn advance(&mut self, at: usize, c: char) -> f64 {
        self(at, c)
    }
}

/// How many times a line longer than its characters say is broken sooner.
const SOONER: usize = 8;

/// Breaks `paragraph` into the lines a box `width` wide holds (12.7.3.3's multiline
/// layout), handing the bytes of each to `each` in order until it returns `false`, and
/// says whether it never did.
///
/// A line ends at the last opportunity UAX #14 allows that fits: after a space,
/// after a hyphen, between two ideographs, by the
/// untailored algorithm ([`Tailoring::UAX14`]), since an annotation has no
/// `line-break` to tailor it by. A word wider than the box is broken where
/// no opportunity is, between two of its typographic character units
/// (UAX #29's extended grapheme clusters, a mark never starting one), as many
/// as fit and at least one; and an opportunity inside a unit is no break at
/// all. So a letter keeps its marks, a Hangul syllable its jamo, an emoji its
/// modifier and the rest of its ZWJ sequence, and a flag both its halves,
/// however narrow the box. `measure` says how wide each is at the size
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
pub(crate) fn wrap(
    paragraph: &str,
    measure: &mut dyn Measure,
    width: f64,
    each: &mut dyn FnMut(Range<usize>) -> bool,
) -> bool {
    let mut breaks = Opportunities::new(paragraph);
    let mut start = 0usize;
    loop {
        let mut end = line_end(paragraph, start, measure, width, &mut breaks);
        for _ in 0..SOONER {
            let line = start..start + shown(paragraph, start, end);
            let over = measure.length(line.clone()).unwrap_or(0.0) - width;
            if over <= width.abs() * 1e-9 {
                break;
            }
            let characters = paragraph.get(line).unwrap_or("").char_indices();
            let said: f64 = characters
                .map(|(at, c)| measure.advance(start + at, c))
                .sum();
            let sooner = line_end(paragraph, start, measure, said - over, &mut breaks);
            if sooner >= end {
                break;
            }
            end = sooner;
        }
        if !each(start..start + shown(paragraph, start, end)) {
            return false;
        }
        if end >= paragraph.len() {
            return true;
        }
        start = end;
    }
}

/// How much of the line from `start` to `end` is shown: all but the spaces it ends in.
fn shown(paragraph: &str, start: usize, end: usize) -> usize {
    let line = paragraph.get(start..end).unwrap_or("");
    line.trim_end_matches(' ').len()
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
pub(crate) fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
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
    measure: &mut dyn Measure,
    width: f64,
    breaks: &mut Opportunities<'_>,
) -> usize {
    let rest = paragraph.get(start..).unwrap_or("");
    let mut used = 0.0;
    let mut over = None;
    for (offset, c) in rest.char_indices() {
        used += measure.advance(start + offset, c);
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
