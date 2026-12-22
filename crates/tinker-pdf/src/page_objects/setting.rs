//! Text set in a run's style: the codes that show it in the order they are
//! drawn, each with what it stands for, and the operators that draw them
//! (`docs/design/page-objects.md`, "Text found on a line").

use std::ops::Range;

use tinker_pdf_content::{write_operation, Token};
use tinker_pdf_cos::encode_text_string;
use tinker_pdf_shape::bidi::{mirror, reorder, Level, Paragraph};
use tinker_pdf_shape::unicode::{
    bidi_class, default_ignorable, indic_positional, indic_syllabic, joining_type, BidiClass,
    IndicPositional, IndicSyllabic, JoiningType,
};

use super::codes::{Codes, Finds, Lacks, Spelled};
use super::cuts::Value;
use super::scope::ReadScope;
use crate::shaping::{spans_read, Placed};

/// A glyph of a text as it is set.
#[derive(Clone, Debug)]
pub(super) struct SetGlyph {
    /// The code that shows it.
    pub(super) code: Spelled,
    /// What it stands for in the text.
    pub(super) text: String,
    /// Where in the text that begins.
    pub(super) cluster: usize,
}

/// `value` in the codes of the font `name` of `resources`, in the order they are
/// drawn: left to right, or down a column. `finds` are the font's ways to show a
/// text.
///
/// # Errors
///
/// The first character the font cannot show, and what it lacks for it: a code, a
/// glyph where the text is to be seen, or, for a character whose glyph depends
/// on the ones beside it, the means to say which.
pub(super) fn set(
    resources: &ReadScope<'_>,
    name: &[u8],
    value: &Value,
    finds: &mut Finds,
    vertical: bool,
) -> Result<Vec<SetGlyph>, Lacks> {
    let text = &*value.text;
    let paragraph = Paragraph::new(text, value.direction);
    let line = paragraph.line(0..paragraph.len());
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    // Stretches of one level, in the order they read.
    let mut stretches: Vec<(Level, Range<usize>)> = Vec::new();
    for (at, level) in line.levels().iter().enumerate() {
        match stretches.last_mut().filter(|(last, _)| last == level) {
            Some((_, places)) => places.end = at + 1,
            None => stretches.push((*level, at..at + 1)),
        }
    }
    let levels: Vec<Level> = stretches.iter().map(|(level, _)| *level).collect();
    let drawn = |codes: &Codes| -> Result<Vec<SetGlyph>, Lacks> {
        let mut out = Vec::new();
        for stretch in reorder(&levels) {
            let (level, places) = &stretches[stretch];
            // 9.7.4.3 has a column go down whatever it holds.
            let turns = level.is_rtl() && !vertical;
            let characters = characters.get(places.clone()).unwrap_or_default();
            let mut glyphs = in_codes(codes, characters, turns, |text| {
                codes.pieces(text, finds, name, resources)
            })?;
            if turns {
                glyphs.reverse();
            }
            out.append(&mut glyphs);
        }
        match codes.misread(out.iter().map(|glyph| &glyph.code)) {
            Some(character) => Err(Lacks::Code(character)),
            None => Ok(out),
        }
    };
    let first = text.chars().next().unwrap_or_default();
    resources.codes(name, drawn).ok_or(Lacks::Code(first))?
}

/// The codes that show `characters`, which stand at one level, in the order they
/// read, mirrored where the level `turns` them (UAX #9 L4).
fn in_codes(
    codes: &Codes,
    characters: &[(usize, char)],
    turns: bool,
    pieces: impl FnOnce(&str) -> Result<Vec<Spelled>, Lacks>,
) -> Result<Vec<SetGlyph>, Lacks> {
    if let Some(leans) = characters
        .iter()
        .map(|(_, c)| *c)
        .find(|c| leans_on_others(*c, turns))
    {
        return Err(Lacks::Glyph(leans));
    }
    // What draws nothing and has no code goes with the character before it, or
    // the one after where it comes first.
    let silent = |c: char| default_ignorable(c) && !codes.has(c);
    let mut drawn = String::new();
    let mut from: Vec<(usize, usize)> = Vec::new();
    for (at, (_, c)) in characters.iter().enumerate() {
        if !silent(*c) {
            let facing = turns.then(|| mirror(*c, Level::RTL)).flatten();
            from.push((drawn.len(), at));
            drawn.push(facing.unwrap_or(*c));
        }
    }
    let mut out = Vec::new();
    let mut end = 0;
    let mut place = 0;
    for code in pieces(&drawn)? {
        let begin = end;
        end += code.reads.len();
        // From the character it begins at, or the first of all, up to the one
        // the next begins at.
        let first = from.get(place).map_or(0, |(_, at)| *at);
        while from.get(place).is_some_and(|(at, _)| *at < end) {
            place += 1;
        }
        let after = from.get(place).map_or(characters.len(), |(_, at)| *at);
        let first = if begin == 0 { 0 } else { first };
        let stands = characters.get(first..after).unwrap_or_default();
        out.push(SetGlyph {
            code,
            text: stands.iter().map(|(_, c)| *c).collect(),
            cluster: stands.first().map_or(0, |(at, _)| *at),
        });
    }
    Ok(out)
}

/// Whether the glyph that draws a character is another beside other characters,
/// or stands elsewhere than after them, so that no code alone says it: a letter
/// that joins the ones beside it, a jamo that makes a syllable with them, a sign
/// drawn before the letter it follows or that makes one of two, and, in a line
/// drawn from its end, a mark.
fn leans_on_others(c: char, turns: bool) -> bool {
    if default_ignorable(c) {
        return false;
    }
    let joins = !matches!(joining_type(c), JoiningType::U | JoiningType::T);
    let jamo =
        matches!(c, '\u{1100}'..='\u{11FF}' | '\u{A960}'..='\u{A97F}' | '\u{D7B0}'..='\u{D7FF}');
    let stacks = matches!(
        indic_syllabic(c),
        IndicSyllabic::Virama | IndicSyllabic::InvisibleStacker
    );
    let before = matches!(
        indic_positional(c),
        IndicPositional::Left
            | IndicPositional::LeftAndRight
            | IndicPositional::TopAndLeft
            | IndicPositional::TopAndLeftAndRight
            | IndicPositional::BottomAndLeft
            | IndicPositional::TopAndBottomAndLeft
    );
    let mark = turns && bidi_class(c) == BidiClass::NSM;
    joins || jamo || stacks || before || mark
}

/// Operators that show text, a `TJ` at a time.
#[derive(Debug, Default)]
pub(super) struct Showing {
    out: Vec<u8>,
    /// What the `TJ` being gathered shows.
    open: Vec<Token>,
}

impl Showing {
    pub(super) fn number(&mut self, number: f64) {
        self.open.push(Token::Number(number));
    }

    pub(super) fn string(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.open.push(Token::String(bytes.to_vec()));
        }
    }

    /// Shows `glyphs`, those that together read otherwise than the text they
    /// stand for in a span that states it (14.9.4).
    pub(super) fn glyphs(&mut self, glyphs: &[SetGlyph]) {
        let placed: Vec<Placed> = glyphs
            .iter()
            .map(|glyph| Placed {
                id: 0,
                text: glyph.text.clone(),
                x: 0.0,
                rise: 0.0,
                inserted: false,
                cluster: u32::try_from(glyph.cluster).unwrap_or(u32::MAX),
            })
            .collect();
        let reads: Vec<String> = glyphs.iter().map(|g| g.code.reads.clone()).collect();
        let mut spans = spans_read(&placed, &reads).unwrap_or_default().into_iter();
        let mut span = spans.next();
        let mut shown = Vec::new();
        for (at, glyph) in glyphs.iter().enumerate() {
            if let Some((_, text)) = span.as_ref().filter(|(places, _)| places.start == at) {
                self.string(&std::mem::take(&mut shown));
                self.begin_stating(text);
            }
            shown.extend_from_slice(&glyph.code.bytes);
            if span
                .as_ref()
                .is_some_and(|(places, _)| places.end == at + 1)
            {
                self.string(&std::mem::take(&mut shown));
                self.flush();
                write_operation(&mut self.out, &[], b"EMC");
                span = spans.next();
            }
        }
        self.string(&shown);
    }

    fn begin_stating(&mut self, text: &str) {
        self.flush();
        let operands = [
            Token::Name(b"Span".to_vec()),
            Token::DictOpen,
            Token::Name(b"ActualText".to_vec()),
            Token::String(text_string(text)),
            Token::DictClose,
        ];
        write_operation(&mut self.out, &operands, b"BDC");
    }

    fn flush(&mut self) {
        let open = std::mem::take(&mut self.open);
        match open.as_slice() {
            [] => {}
            [Token::String(_)] => write_operation(&mut self.out, &open, b"Tj"),
            _ => {
                let array = [&[Token::ArrayOpen], &*open, &[Token::ArrayClose]].concat();
                write_operation(&mut self.out, &array, b"TJ");
            }
        }
    }

    /// The operators, no line feed after the last.
    pub(super) fn finish(mut self) -> Vec<u8> {
        self.flush();
        self.out.pop();
        self.out
    }
}

/// `text` as a text string (7.9.2.2) every version of a reader takes.
pub(super) fn text_string(text: &str) -> Vec<u8> {
    encode_text_string(text, (1, 7)).bytes
}

#[cfg(test)]
mod tests {
    use tinker_pdf_shape::bidi::BaseDirection;

    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::DocumentBuilder;

    /// The characters `/F1` of every page here has a code for, from `a` on,
    /// beside the ones of its base encoding.
    const HAS: [char; 12] = [
        'a', 'b', '\u{301}', '\u{5D0}', '\u{5D1}', '\u{5B8}', '\u{628}', '\u{915}', '\u{94D}',
        '\u{93F}', '\u{1100}', '\u{1161}',
    ];

    /// How `text`, of a paragraph that goes `direction`, is set in that font, and
    /// the operators that show it so.
    fn set(text: &str, direction: BaseDirection) -> Result<(Vec<SetGlyph>, String), Lacks> {
        let names = HAS.map(|c| format!("uni{:04X}", u32::from(c)));
        let mut builder = DocumentBuilder::new();
        let widths = [500; HAS.len()];
        assert!(builder.add_named_font(
            b"F1",
            b"Helvetica",
            b'a',
            &names.each_ref().map(|name| &**name),
            &widths
        ));
        builder.add_page(100.0, 100.0, |page| page.raw(b"BT /F1 9 Tf (a) Tj ET"));
        let document = authored("a font of twelve characters", builder.finish());
        let page = super::super::read(&document.editor(), 0).expect("the page reads");
        let resources = ReadScope::of_page(&page.source, None);
        let mut finds = resources
            .codes(b"F1", |codes| codes.finds(&[], true))
            .expect("the font");
        let value = Value {
            text: text.to_owned(),
            direction,
            room: (0.0, 0.0),
            before: 0.0,
        };
        let glyphs = super::set(&resources, b"F1", &value, &mut finds, false)?;
        let mut showing = Showing::default();
        showing.glyphs(&glyphs);
        let shows = showing.finish();
        Ok((glyphs, shows.iter().map(|byte| char::from(*byte)).collect()))
    }

    /// A character is not shown by its code where the glyph for it is another
    /// beside others, or stands elsewhere than after them: a letter that joins, a
    /// conjunct, a vowel sign that goes before its consonant, a jamo, and a point
    /// in a line drawn from its end. One that stands after its letter is.
    #[test]
    fn what_leans_on_its_neighbours_is_not_shown_by_its_code() {
        use BaseDirection::{LeftToRight, RightToLeft};
        for (text, direction, leans) in [
            ("a\u{628}", LeftToRight, '\u{628}'),
            ("\u{915}\u{94D}\u{915}", LeftToRight, '\u{94D}'),
            ("\u{915}\u{93F}", LeftToRight, '\u{93F}'),
            ("\u{1100}\u{1161}", LeftToRight, '\u{1100}'),
            ("\u{5D0}\u{5B8}", RightToLeft, '\u{5B8}'),
        ] {
            let refused = set(text, direction).expect_err(text);
            assert_eq!(refused, Lacks::Glyph(leans), "{text}");
        }
        let snowman = set("a\u{2603}", LeftToRight).expect_err("no code for it");
        assert_eq!(snowman, Lacks::Code('\u{2603}'));
        let (glyphs, shows) = set("a\u{301}\u{915}", LeftToRight).expect("each by its code");
        assert_eq!((glyphs.len(), &*shows), (3, "(ach) Tj"));
    }

    /// What draws nothing and has no code goes along with the character it stands
    /// after, or before where it is the first, and a span says it; and a bracket
    /// that is turned has the code of the one it faces, and a span that says which
    /// it is.
    #[test]
    fn what_the_codes_do_not_say_a_span_does() {
        let says = |text, direction| {
            let (glyphs, shows) = set(text, direction).expect("it is shown");
            let texts = glyphs.into_iter().map(|glyph| glyph.text);
            (texts.collect::<Vec<_>>(), shows)
        };
        let utf16 = |text: &str| {
            let units = text.encode_utf16().flat_map(u16::to_be_bytes);
            let units: String = units.map(char::from).collect();
            format!("\u{FE}\u{FF}{units}")
                .replace('(', "\\(")
                .replace(')', "\\)")
        };
        let left = BaseDirection::LeftToRight;
        let (texts, shows) = says("a\u{200B}b", left);
        assert_eq!(texts, ["a\u{200B}", "b"]);
        let span = format!(
            "/Span <</ActualText ({})>> BDC\n(a) Tj\nEMC\n(b) Tj",
            utf16("a\u{200B}")
        );
        assert_eq!(shows, span);
        assert_eq!(says("\u{200B}ab", left).0, ["\u{200B}a", "b"]);

        let (texts, shows) = says("(\u{5D0}\u{5D1}", BaseDirection::RightToLeft);
        assert_eq!(texts, ["\u{5D1}", "\u{5D0}", "("]);
        assert_eq!(
            shows,
            "(ed) Tj\n/Span <</ActualText (\\()>> BDC\n(\\)) Tj\nEMC"
        );
        assert_eq!(
            says("ab", left),
            (vec!["a".to_string(), "b".to_string()], "(ab) Tj".into())
        );
    }
}
