//! What a look's text can be set in: a font of the document's, drawn by its
//! codes or shaped through its program, one of the fourteen standard fonts, and
//! a font of a registered character collection
//! (`docs/design/annotation-looks.md`, Text). The fonts an appearance carries a
//! program for itself are `own`'s.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::build::to_unicode_cmap_over;
use crate::fill::{self, Placed, Shapeable, ShapedLine, Shaping};
use crate::font::{Font, FontKind};
use crate::name::Name;
use crate::object::{Dict, Object, PdfString};
use crate::resolve::Resolve;
use crate::write::{StreamData, Written};
use tinker_pdf_font::cmap::CodespaceRange;
use tinker_pdf_font::{
    glyph_name_for_char, glyph_name_to_char, CMap, Cff, Sfnt, Standard14, Type1,
};
use tinker_pdf_shape::bidi::{mirror, BaseDirection, Level, Paragraph};
use tinker_pdf_shape::shape::{itemize, Run};
use tinker_pdf_shape::unicode::{
    bidi_class, canonical_composite, default_ignorable, indic_positional, indic_syllabic,
    joining_type, mark_category, BidiClass, IndicPositional, IndicSyllabic, JoiningType,
    MarkCategory,
};
use tinker_pdf_shape::Plans;
use tinker_pdf_unicode::grapheme::Units;
use tinker_pdf_unicode::unicode::{
    east_asian_width, grapheme_break, is_emoji_presentation, is_extended_pictographic, is_mark,
    Eaw, Gcb,
};

use super::own::{dictionary, Objects};

/// A font text can be set in.
///
/// Every number is in thousandths of an em.
pub(super) trait Face {
    /// The name the content selects it by.
    fn name(&self) -> &[u8];

    /// Whether it draws `cluster` on its own: an extended grapheme cluster, or a word
    /// of them, joined ([`units`]).
    fn draws(&self, cluster: &str) -> bool;

    /// The glyphs of `run` of `text` at `size`, in the order they are drawn, or
    /// `None` where no code of the font's draws one of them.
    fn set(&self, text: &str, run: &Run, size: f64) -> Option<ShapedLine>;

    /// How far a reader goes on past `code`.
    fn width(&self, code: u32) -> f64;

    /// What a reader takes `code` for; nothing where the font does not say.
    fn reads(&self, code: u32) -> String;

    /// The byte of every character a simple font draws, for text that asks
    /// nothing else of it.
    fn bytes(&self) -> Option<&HashMap<char, u8>> {
        None
    }

    /// The font itself, where it writes columns.
    fn column(&self) -> Option<&Font> {
        None
    }

    /// Records that `glyph` is drawn, for `says`.
    fn keep(&self, _glyph: &Placed, _says: &str) {}

    /// The name of the face a view stood in, where it is one.
    fn stands_in(&self) -> Option<&str> {
        None
    }

    /// The font as the appearance's resources hold it, with the objects of its own
    /// it needs added to `objects`.
    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object;
}

/// Each extended grapheme cluster of `text`, with the byte it starts at.
pub(super) fn clusters(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut ends = Units::clusters(text).skip(1);
    let mut start = 0usize;
    std::iter::from_fn(move || {
        let end = ends.next()?;
        let cluster = (start, text.get(start..end)?);
        start = end;
        Some(cluster)
    })
}

/// Whether `text` asks nothing of a font but a glyph for each of its characters beside
/// the last, left to right: none of them is right to left, joins its neighbours, forms
/// a conjunct or a syllable with them, is drawn over or before the character it
/// follows, or is not drawn.
pub(super) fn is_simple(text: &str) -> bool {
    text.chars().all(|c| {
        !matches!(
            bidi_class(c),
            BidiClass::R
                | BidiClass::AL
                | BidiClass::AN
                | BidiClass::LRE
                | BidiClass::LRO
                | BidiClass::RLE
                | BidiClass::RLO
                | BidiClass::PDF
                | BidiClass::LRI
                | BidiClass::RLI
                | BidiClass::FSI
                | BidiClass::PDI
        ) && stands_alone(c)
            && !is_mark(c)
            && !default_ignorable(c)
            && !matches!(grapheme_break(c), Gcb::L | Gcb::V | Gcb::T)
    })
}

/// What of `text` is drawn in one font wherever one draws all of it, with the byte it
/// starts at: a word whose letters join or form conjuncts, and any other extended
/// grapheme cluster.
pub(super) fn units(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut each = clusters(text).peekable();
    let joins = |cluster: &str| !cluster.chars().all(stands_alone);
    std::iter::from_fn(move || {
        let (start, cluster) = each.next()?;
        let mut end = start + cluster.len();
        if joins(cluster) {
            while let Some((_, next)) = each.next_if(|(_, next)| joins(next)) {
                end += next.len();
            }
        }
        Some((start, text.get(start..end)?))
    })
}

/// Whether `c` is drawn as its own glyph where it is typed, whatever is beside it.
fn stands_alone(c: char) -> bool {
    !matches!(
        joining_type(c),
        JoiningType::R | JoiningType::D | JoiningType::L | JoiningType::C
    ) && !matches!(
        indic_syllabic(c),
        IndicSyllabic::Virama
            | IndicSyllabic::InvisibleStacker
            | IndicSyllabic::ReorderingKiller
            | IndicSyllabic::ConsonantWithStacker
            | IndicSyllabic::ConsonantPrefixed
            | IndicSyllabic::ConsonantPrecedingRepha
            | IndicSyllabic::ConsonantSubjoined
    ) && !matches!(
        indic_positional(c),
        IndicPositional::Left
            | IndicPositional::LeftAndRight
            | IndicPositional::BottomAndLeft
            | IndicPositional::TopAndLeft
            | IndicPositional::TopAndLeftAndRight
            | IndicPositional::TopAndBottomAndLeft
    )
}

/// A code, how many bytes it is written in, and how far it takes the line.
#[derive(Clone, Copy)]
pub(super) struct Code {
    pub(super) code: u32,
    pub(super) bytes: u8,
    pub(super) advance: f64,
}

/// How far a character drawn as another takes the line.
enum Room {
    /// As far as this one does.
    Of(char),
    /// This many thousandths of an em.
    Wide(f64),
}

/// The character `c` is drawn as by a font with no glyph of its own for it: the
/// hyphens as one; the Greek letters Delta, Omega and mu as the increment, the ohm and
/// the micro sign, whose glyphs are theirs, and the signs as the letters; and as a
/// space the no-break space and the spaces the Unicode Standard gives a width (§6.2
/// Table 6-2).
fn drawn_as(c: char) -> Option<(char, Room)> {
    let twin = match c {
        '\u{2010}' | '\u{2011}' => Some('-'),
        '\u{394}' => Some('\u{2206}'),
        '\u{2206}' => Some('\u{394}'),
        '\u{3A9}' => Some('\u{2126}'),
        '\u{2126}' => Some('\u{3A9}'),
        '\u{3BC}' => Some('\u{B5}'),
        '\u{B5}' => Some('\u{3BC}'),
        _ => None,
    };
    if let Some(twin) = twin {
        return Some((twin, Room::Of(twin)));
    }
    let room = match c {
        '\u{A0}' => Room::Of(' '),
        '\u{2000}' | '\u{2002}' => Room::Wide(500.0),
        '\u{2001}' | '\u{2003}' | '\u{3000}' => Room::Wide(1000.0),
        '\u{2004}' => Room::Wide(1000.0 / 3.0),
        '\u{2005}' => Room::Wide(250.0),
        '\u{2006}' => Room::Wide(1000.0 / 6.0),
        // As wide as a digit, and as a full stop.
        '\u{2007}' => Room::Of('0'),
        '\u{2008}' => Room::Of('.'),
        '\u{2009}' | '\u{202F}' => Room::Wide(200.0),
        '\u{200A}' => Room::Wide(100.0),
        '\u{205F}' => Room::Wide(4000.0 / 18.0),
        _ => return None,
    };
    Some((' ', room))
}

/// The glyphs of `cluster` at `level`, from its start, in a font asked for a character
/// at a time: the one character it is equivalent to, or its base and what follows it.
/// A mark goes over the base, over its middle where the font gives the mark room of
/// its own; and beside it go a spacing mark and the rest of an emoji sequence, which
/// are what they stand for where nothing joins them (UTS #51).
///
/// `None` where a character has no code, nor one it is drawn as, and for a cluster
/// only shaping draws.
pub(super) fn codes_for(
    cluster: &str,
    level: Level,
    code_of: &dyn Fn(char) -> Option<Code>,
) -> Option<ShapedLine> {
    let shown: Vec<char> = cluster.chars().filter(|c| !default_ignorable(*c)).collect();
    if !shown.iter().all(|c| stands_alone(*c)) {
        return None;
    }
    let code_of = |c: char| {
        code_of(c).or_else(|| {
            let (other, room) = drawn_as(c)?;
            let code = code_of(other)?;
            let advance = match room {
                Room::Of(same) => code_of(same)?.advance,
                Room::Wide(ems) => ems,
            };
            Some(Code { advance, ..code })
        })
    };
    let mut line = ShapedLine::default();
    let mut place = |code: Code, x: f64, advance: f64| {
        line.glyphs.push(Placed {
            code: code.code,
            bytes: code.bytes,
            x,
            rise: 0.0,
            advance,
            cluster: 0,
        });
        line.advance += advance;
        line.advance
    };
    let whole = canonical_composite(&shown).or_else(|| syllable(&shown));
    if let Some(code) = whole.and_then(code_of) {
        place(code, 0.0, code.advance);
        return Some(line);
    }
    // Where the pen is, and the room of the last glyph that moved it.
    let (mut pen, mut base) = (0.0, 0.0);
    for (at, c) in shown.into_iter().enumerate() {
        let code = code_of(mirror(c, level).unwrap_or(c))?;
        let over = matches!(mark_category(c), Some(MarkCategory::Mn | MarkCategory::Me));
        if at > 0 && over {
            let back = if code.advance == 0.0 {
                0.0
            } else {
                (base + code.advance) / 2.0
            };
            place(code, pen - back, 0.0);
            continue;
        }
        let beside = is_mark(c) || is_extended_pictographic(c) || is_emoji_presentation(c);
        if at > 0 && !beside {
            return None;
        }
        pen = place(code, pen, code.advance);
        base = code.advance;
    }
    Some(line)
}

/// The Hangul syllable a leading consonant, a vowel and a final consonant are, or a
/// syllable without a final consonant and the one it takes, by the Unicode Standard's
/// §3.12.
fn syllable(jamo: &[char]) -> Option<char> {
    let index = |c: char, base: u32, count: u32| {
        u32::from(c)
            .checked_sub(base)
            .filter(|index| *index < count)
    };
    // The final consonants are counted from one: none is zero.
    let last = |c: char| Some(1 + index(c, 0x11A8, 27)?);
    let open = |lead: char, vowel: char| {
        Some((index(lead, 0x1100, 19)? * 21 + index(vowel, 0x1161, 21)?) * 28)
    };
    let of = match *jamo {
        [lead, vowel, end] => open(lead, vowel)? + last(end)?,
        [first, second] => match index(first, 0xAC00, 11_172) {
            Some(of) => of + last(second).filter(|_| of % 28 == 0)?,
            None => open(first, second)?,
        },
        _ => return None,
    };
    char::from_u32(0xAC00 + of)
}

/// `run` of `text` in a font asked for a character at a time.
pub(super) fn set_by_codes(
    text: &str,
    run: &Run,
    code_of: &dyn Fn(char) -> Option<Code>,
) -> Option<ShapedLine> {
    let slice = text.get(run.text.clone())?;
    let mut each: Vec<(usize, &str)> = clusters(slice).collect();
    if !run.direction().is_forward() {
        each.reverse();
    }
    let mut line = ShapedLine::default();
    for (at, cluster) in each {
        let drawn = codes_for(cluster, run.level, code_of)?;
        line.glyphs
            .extend(drawn.glyphs.into_iter().map(|glyph| Placed {
                x: line.advance + glyph.x,
                cluster: run.text.start + at,
                ..glyph
            }));
        line.advance += drawn.advance;
    }
    Some(line)
}

/// `run` of `text` shaped through `face`, or `None` where `code_for` has no code for
/// a glyph it takes.
pub(super) fn set_by_shaping(
    text: &str,
    run: &Run,
    size: f64,
    (face, plans): (&Sfnt<'_>, &Plans),
    code_for: impl Fn(u16) -> Option<(u32, u8)>,
) -> Option<ShapedLine> {
    let shaped = fill::shaper(face, plans, false, Some(size)).shape(text, run);
    let mut line = ShapedLine::default();
    fill::place_run(text, &shaped, None, code_for, &mut line);
    line.unwritable.is_empty().then_some(line)
}

/// Whether `face`, which shapes what it sets, draws `cluster`, or a word of them, on
/// its own.
pub(super) fn draws_shaped(face: &dyn Face, cluster: &str) -> bool {
    let paragraph = Paragraph::new(cluster, BaseDirection::Auto);
    itemize(cluster, &paragraph)
        .iter()
        .all(|run| face.set(cluster, run, 12.0).is_some())
}

/// Whether the characters `face` maps to its glyphs are characters: a (3,0) `cmap`, or
/// a Macintosh one, is of a font's own codes (9.6.6.4).
pub(super) fn is_text(face: &Sfnt<'_>) -> bool {
    matches!(face.text_subtable(), Some((0, _) | (3, 1 | 10)))
}

/// The codes drawn in a composite font, each with how many bytes it is written in and
/// the first text it stood for.
#[derive(Default)]
struct Said(RefCell<BTreeMap<u32, (u8, String)>>);

impl Said {
    fn keep(&self, glyph: &Placed, says: &str) {
        let mut drawn = self.0.borrow_mut();
        let (_, said) = drawn
            .entry(glyph.code)
            .or_insert_with(|| (glyph.bytes, String::new()));
        if said.is_empty() {
            says.clone_into(said);
        }
    }

    fn of(&self, code: u32) -> String {
        let drawn = self.0.borrow();
        drawn.get(&code).map_or("", |(_, said)| said).to_owned()
    }

    /// `font`, whose codes are of `codespaces`, with a `/ToUnicode` that says it.
    fn over(
        &self,
        doc: &dyn Resolve,
        mut font: Dict,
        codespaces: &[CodespaceRange],
        objects: &mut Objects,
    ) -> Object {
        let drawn = self.0.borrow();
        let codes = drawn
            .iter()
            .map(|(code, (bytes, said))| (*code, *bytes, said.as_str()));
        if let Some(data) = to_unicode_cmap_over(codespaces, codes) {
            let dict = Dict::new();
            let stream = objects.add(doc, Written::Stream(StreamData { dict, data }));
            font.insert(Name::TO_UNICODE, Object::Ref(stream));
        }
        Object::Ref(objects.add(doc, Written::Object(Object::Dict(font))))
    }
}

/// A font of the document's, as the form's `/DR` holds it.
struct Held {
    name: Vec<u8>,
    resource: Object,
    dict: Dict,
    font: Rc<Font>,
    /// What the codes drawn stood for, in a composite font.
    said: Said,
}

impl Held {
    /// What the file itself says `code` stands for: `/ToUnicode`'s text, else a simple
    /// font's encoding's; and for a composite font's code it says nothing of, what it
    /// was drawn for. What else such a code stands for is its collection's to say
    /// (9.10.2), in CMaps a reader may not have.
    fn reads(&self, code: u32) -> String {
        if self.font.kind() == FontKind::Type0 {
            let text = self.font.to_unicode_text(code);
            text.unwrap_or_else(|| self.said.of(code))
        } else {
            self.font.text_of(code)
        }
    }

    fn keep(&self, glyph: &Placed, says: &str) {
        if self.font.kind() == FontKind::Type0 {
            match self.font.to_unicode_text(glyph.code) {
                Some(text) => self.said.keep(glyph, &text),
                None => self.said.keep(glyph, says),
            }
        }
    }

    /// The font as the form's `/DR` holds it, or, where a code was drawn that the file
    /// says nothing of, one of the look's own that differs in its `/ToUnicode`.
    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object {
        let unsaid = self.said.0.borrow().iter().any(|(code, (_, said))| {
            !said.is_empty() && self.font.to_unicode_text(*code).is_none()
        });
        if unsaid {
            let codespaces = self.font.codespaces();
            self.said.over(doc, self.dict.clone(), &codespaces, objects)
        } else {
            self.resource.clone()
        }
    }
}

/// A font drawn by its codes, each glyph where the last one's width leaves it.
struct Coded {
    held: Held,
    codes: Codes,
}

/// How a font's codes are reached from characters.
enum Codes {
    /// A byte each, and what the widths it has are multiplied by.
    Bytes(HashMap<char, u8>, f64),
    /// A composite font's.
    Composite(Composite),
}

/// What a composite font says of its codes.
struct Composite {
    /// Its collection's CMap from UTF-32.
    collection: Option<CMap>,
    /// The program it embeds, which has to have the glyph.
    program: Option<Vec<u8>>,
}

impl Coded {
    fn code_of(&self, c: char) -> Option<Code> {
        let font = &self.held.font;
        let (code, bytes) = match &self.codes {
            Codes::Bytes(codes, _) => (u32::from(*codes.get(&c)?), 1),
            Codes::Composite(composite) => composite.code_of(font, c)?,
        };
        let advance = if font.is_vertical() {
            -font.vertical_metrics(font.cid_of(code)).2
        } else {
            self.width(code)
        };
        Some(Code {
            code,
            bytes,
            advance,
        })
    }
}

impl Face for Coded {
    fn name(&self) -> &[u8] {
        &self.held.name
    }

    fn draws(&self, cluster: &str) -> bool {
        codes_for(cluster, Level::LTR, &|c| self.code_of(c)).is_some()
    }

    fn set(&self, text: &str, run: &Run, _size: f64) -> Option<ShapedLine> {
        set_by_codes(text, run, &|c| self.code_of(c))
    }

    fn width(&self, code: u32) -> f64 {
        let scale = match &self.codes {
            Codes::Bytes(_, scale) => *scale,
            Codes::Composite(_) => 1.0,
        };
        self.held.font.width_of(code).0 * scale
    }

    fn reads(&self, code: u32) -> String {
        self.held.reads(code)
    }

    fn bytes(&self) -> Option<&HashMap<char, u8>> {
        match &self.codes {
            Codes::Bytes(codes, _) => Some(codes),
            Codes::Composite(_) => None,
        }
    }

    fn column(&self) -> Option<&Font> {
        self.held.font.is_vertical().then_some(&*self.held.font)
    }

    fn keep(&self, glyph: &Placed, says: &str) {
        self.held.keep(glyph, says);
    }

    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object {
        self.held.resource(doc, objects)
    }
}

impl Composite {
    /// `font`, a composite one, by what it says of its codes; `None` where it says nothing of
    /// them, and where this build does not know what it says.
    fn of(doc: &dyn Resolve, font: &Font) -> Option<Composite> {
        let collection = collection_of(font);
        let is_said = font.has_encoding_cmap()
            && !font.encoding_is_approximate()
            && (font.has_to_unicode() || collection.is_some());
        is_said.then(|| Composite {
            collection,
            program: font
                .program()
                .and_then(|program| doc.stream_decoded(program.stream).ok()),
        })
    }

    /// The code of `c`: the one `/ToUnicode` reads as it, else the one its CID in
    /// the font's collection has, where the font has a glyph for it. Of a CID's codes,
    /// it is the one that is `c` itself under a CMap from Unicode: a CID stands for a
    /// radical and for the ideograph drawn as it is.
    fn code_of(&self, font: &Font, c: char) -> Option<(u32, u8)> {
        let by_text = font.code_for_char(c).map(|code| font.cid_of(code));
        let by_collection = || {
            self.collection
                .as_ref()
                .and_then(|cmap| cmap.cid(u32::from(c)))
                .filter(|cid| *cid != 0)
        };
        let cid = by_text
            .filter(|cid| self.has_glyph(font, *cid))
            .or_else(|| by_collection().filter(|cid| self.has_glyph(font, *cid)))?;
        let (units, count) = utf16_of(c);
        match &font.decode(units.get(..usize::from(count))?)[..] {
            [itself] if itself.bytes == count && font.mapped_cid(itself.code) == Some(cid) => {
                Some((itself.code, count))
            }
            _ => font.code_for_cid(cid),
        }
    }

    fn has_glyph(&self, font: &Font, cid: u32) -> bool {
        let Some(program) = &self.program else {
            return true;
        };
        if let Some(face) = Sfnt::parse(program) {
            let glyph = font.gid_for_cid(cid);
            return glyph != 0 && face.glyph_count().is_none_or(|count| glyph < count);
        }
        Cff::parse(program).is_none_or(|cff| {
            if cff.is_cid() {
                cff.gid_for_cid(cid).is_some_and(|glyph| glyph != 0)
            } else {
                cid != 0 && usize::try_from(cid).is_ok_and(|glyph| glyph < cff.glyph_count())
            }
        })
    }
}

/// A composite font shaped through the program it embeds.
struct Shaped {
    held: Held,
    shapeable: Shapeable,
}

impl Face for Shaped {
    fn name(&self) -> &[u8] {
        &self.held.name
    }

    fn draws(&self, cluster: &str) -> bool {
        draws_shaped(self, cluster)
    }

    fn set(&self, text: &str, run: &Run, size: f64) -> Option<ShapedLine> {
        let font = &self.held.font;
        if self.shapeable.vertical() {
            // A column is set whole: nothing in it is reordered or turned.
            let slice = text.get(run.text.clone())?;
            let mut line = self.shapeable.line(font, slice, Some(size))?;
            for glyph in &mut line.glyphs {
                glyph.cluster += run.text.start;
            }
            return line.unwritable.is_empty().then_some(line);
        }
        let face = self.shapeable.sfnt()?;
        set_by_shaping(text, run, size, (&face, self.shapeable.plans()), |glyph| {
            self.shapeable.code_for(font, glyph)
        })
    }

    fn width(&self, code: u32) -> f64 {
        self.held.font.width_of(code).0
    }

    fn reads(&self, code: u32) -> String {
        self.held.reads(code)
    }

    fn column(&self) -> Option<&Font> {
        self.shapeable.vertical().then_some(&*self.held.font)
    }

    fn keep(&self, glyph: &Placed, says: &str) {
        self.held.keep(glyph, says);
    }

    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object {
        self.held.resource(doc, objects)
    }
}

/// `c` in UTF-16BE, and how many of the bytes it is.
fn utf16_of(c: char) -> ([u8; 4], u8) {
    let mut units = [0u16; 2];
    let count = if c.encode_utf16(&mut units).len() == 1 {
        2
    } else {
        4
    };
    let [[a, b], [d, e]] = units.map(u16::to_be_bytes);
    ([a, b, d, e], count)
}

/// The ways a font of the document's draws text: a composite one shaped through its
/// program and then by its codes, any other by its codes.
///
/// `resource` is the font as the form's `/DR` holds it, under `name`, and `dict` its
/// dictionary.
pub(super) fn of_document(
    doc: &dyn Resolve,
    name: &[u8],
    resource: &Object,
    dict: &Dict,
    font: &Rc<Font>,
) -> Vec<Rc<dyn Face>> {
    let mut faces: Vec<Rc<dyn Face>> = Vec::new();
    let held = || Held {
        name: name.to_vec(),
        resource: resource.clone(),
        dict: dict.clone(),
        font: font.clone(),
        said: Said::default(),
    };
    let coded = |codes: Codes| Coded {
        held: held(),
        codes,
    };
    match font.kind() {
        FontKind::Type0 => {
            if let Shaping::Yes(shapeable) = Shapeable::of(doc, dict, font) {
                if shapeable.vertical() || shapeable.sfnt().is_some_and(|face| is_text(&face)) {
                    faces.push(Rc::new(Shaped {
                        held: held(),
                        shapeable,
                    }));
                }
            }
            if let Some(composite) = Composite::of(doc, font) {
                faces.push(Rc::new(coded(Codes::Composite(composite))));
            }
        }
        FontKind::Type3 => {
            let (codes, scale) = procedures_of(doc, dict, font);
            faces.push(Rc::new(coded(Codes::Bytes(codes, scale))));
        }
        FontKind::Type1 | FontKind::TrueType => {
            let codes = codes_of(font, glyphs_of(doc, font).as_deref(), true);
            faces.push(Rc::new(coded(Codes::Bytes(codes, 1.0))));
        }
    }
    faces
}

/// The CMap from UTF-32 of a composite font's character collection: which CID the
/// collection gives each character.
fn collection_of(font: &Font) -> Option<CMap> {
    let collection = font.character_collection()?;
    if collection.registry != "Adobe" {
        return None;
    }
    let family = COLLECTIONS
        .iter()
        .find(|family| family.ordering == collection.ordering)?;
    family.cmap("UTF32")
}

/// The byte a simple font draws each character with (9.6.6): the lowest code its
/// encoding and its `/ToUnicode`, where it has one, say is that character
/// ([`Font::char_drawn_by`]), or, for a symbolic font, the glyph its code is named
/// for. `glyphs` says which codes the font's program has a glyph for, where it
/// embeds one; without it a font has those it gives room, where it gives any.
///
/// Where `typed`, a symbolic font draws a character it names no glyph for by the
/// code the character is: what is typed in such a font is its codes.
fn codes_of(font: &Font, glyphs: Option<&[bool]>, typed: bool) -> HashMap<char, u8> {
    let measured = glyphs.is_none() && (0..=255u8).any(|code| is_wide(font, code));
    let has_glyph = |code: u8| match glyphs {
        Some(glyphs) => glyphs.get(usize::from(code)).copied().unwrap_or(false),
        None if measured => is_wide(font, code),
        None => !font.is_symbolic(),
    };
    let mut codes = HashMap::new();
    let symbolic = font.is_symbolic() || font.built_in_encoding().is_some();
    if symbolic && typed {
        for code in (0x20..=0x7Eu8).chain(0xA1..=0xFF) {
            if has_glyph(code) && !is_said(font, code) {
                codes.insert(char::from(code), code);
            }
        }
    }
    for code in (0..=255u8).rev() {
        let c = font.char_drawn_by(code).or_else(|| symbol_of(font, code));
        if let Some(c) = c.filter(|_| has_glyph(code)) {
            codes.insert(c, code);
        }
    }
    codes
}

/// The code by which `font`, one of the document's, draws each of `characters` that it draws
/// as itself in the plain text of a look, whatever is beside it: for whoever sets text in the
/// program that the font embeds.
///
/// There is none for a character that joins those beside it or forms a conjunct with them,
/// whose glyphs only shaping says, nor for any in a Type 3 font, which embeds no program.
#[must_use]
pub fn codes_of_characters(
    doc: &dyn Resolve,
    font: &Font,
    characters: &BTreeSet<char>,
) -> BTreeMap<char, u32> {
    let alone = characters.iter().copied().filter(|c| stands_alone(*c));
    match font.kind() {
        FontKind::Type0 => match Composite::of(doc, font) {
            Some(composite) => alone
                .filter_map(|c| Some((c, composite.code_of(font, c)?.0)))
                .collect(),
            None => BTreeMap::new(),
        },
        FontKind::Type1 | FontKind::TrueType => {
            let codes = codes_of(font, glyphs_of(doc, font).as_deref(), true);
            alone
                .filter_map(|c| Some((c, u32::from(*codes.get(&c)?))))
                .collect()
        }
        FontKind::Type3 => BTreeMap::new(),
    }
}

/// Whether the font, by its `/Widths` or as the standard one it is, gives `code` room.
fn is_wide(font: &Font, code: u8) -> bool {
    matches!(font.width_of(u32::from(code)), (width, true) if width > 0.0)
}

/// Whether the file itself says what `code` of a symbolic font stands for: its
/// `/ToUnicode` or its `/Encoding` does.
fn is_said(font: &Font, code: u8) -> bool {
    let code = u32::from(code);
    font.to_unicode_text(code).is_some() || font.glyph_name(code).is_some()
}

/// The character `code` of a symbolic font is: what `/ToUnicode` reads it as, else
/// the one its glyph is named for.
fn symbol_of(font: &Font, code: u8) -> Option<char> {
    let encoding = font.built_in_encoding();
    if !(font.is_symbolic() || encoding.is_some()) {
        return None;
    }
    let code = u32::from(code);
    if let Some(text) = font.to_unicode_text(code) {
        let mut chars = text.chars();
        return chars.next().filter(|_| chars.next().is_none());
    }
    match encoding {
        Some(encoding) => font.symbolic_glyph_name(code).and_then(|name| {
            encoding
                .unicode_of(name)
                .or_else(|| glyph_name_to_char(name))
        }),
        None => font.glyph_name(code).and_then(glyph_name_to_char),
    }
}

/// Which codes the program a simple font embeds has a glyph for, by the ways a
/// reader looks for one (9.6.6), or `None` where it embeds none that reads.
fn glyphs_of(doc: &dyn Resolve, font: &Font) -> Option<Vec<bool>> {
    let program = doc.stream_decoded(font.program()?.stream).ok()?;
    let character = |code: u8| font.text_asked_by(u32::from(code)).chars().next();
    let names = |code: u8| {
        let by_encoding = font.glyph_name(u32::from(code)).map(str::to_owned);
        by_encoding
            .into_iter()
            .chain(character(code).and_then(glyph_name_for_char))
    };
    let each = |has: &dyn Fn(u8) -> bool| Some((0..=255u8).map(has).collect());
    let glyph = |found: Option<u16>| found.is_some_and(|glyph| glyph != 0);
    if let Some(face) = Sfnt::parse(&program) {
        let outlines = face.table(0x4346_4620).and_then(Cff::parse);
        return each(&|code| {
            glyph(character(code).and_then(|c| face.glyph_for_char(c)))
                || glyph(face.glyph_for_char(char::from(code)))
                || names(code).any(|name| {
                    glyph(face.glyph_for_name(&name))
                        || glyph(outlines.as_ref().and_then(|cff| cff.gid_for_name(&name)))
                })
        });
    }
    if let Some(cff) = Cff::parse(&program) {
        return each(&|code| {
            names(code).any(|name| glyph(cff.gid_for_name(&name))) || glyph(cff.gid_for_code(code))
        });
    }
    let type1 = Type1::parse(&program)?;
    each(&|code| {
        names(code).any(|name| type1.glyph_for_name(name.as_bytes()).is_some())
            || type1.glyph_for_code(code).is_some()
    })
}

/// The byte a Type 3 font draws each character with, by `/ToUnicode` or by the name
/// of the procedure (9.6.5), and how many thousandths of an em a unit of its glyph
/// space is.
fn procedures_of(doc: &dyn Resolve, dict: &Dict, font: &Font) -> (HashMap<char, u8>, f64) {
    let matrix = doc.resolve_key(dict, doc.intern(b"FontMatrix"));
    let across = matrix
        .as_array()
        .and_then(|numbers| doc.resolve(numbers.first()?).as_number())
        .filter(|scale| scale.is_finite());
    let procedures = doc.resolve_key(dict, doc.intern(b"CharProcs"));
    let mut codes = HashMap::new();
    for code in (0..=255u8).rev() {
        let Some(name) = font.glyph_name(u32::from(code)) else {
            continue;
        };
        let drawn = procedures
            .as_dict()
            .is_some_and(|procedures| procedures.contains_key(doc.intern(name.as_bytes())));
        let read = match font.to_unicode_text(u32::from(code)) {
            Some(text) => {
                let mut chars = text.chars();
                chars.next().filter(|_| chars.next().is_none())
            }
            None => glyph_name_to_char(name),
        };
        if let Some(c) = read.filter(|_| drawn) {
            codes.insert(c, code);
        }
    }
    (codes, across.unwrap_or(0.001) * 1000.0)
}

/// One of the fourteen standard fonts (9.6.2.2), as a dictionary of the
/// appearance's own: a text face in WinAnsiEncoding, or with `encoding` for its
/// `/Encoding`, and Symbol and ZapfDingbats in the encoding they have.
///
/// `typed` is whether a character Symbol or ZapfDingbats names no glyph for is drawn
/// by the code it is.
pub(super) fn standard(
    doc: &dyn Resolve,
    name: &[u8],
    base_font: &str,
    encoding: Option<Object>,
    typed: bool,
) -> Rc<dyn Face> {
    let mut dict = Dict::new();
    for (key, value) in [
        (b"Type".as_slice(), b"Font".as_slice()),
        (b"Subtype", b"Type1"),
        (b"BaseFont", base_font.as_bytes()),
    ] {
        dict.insert(doc.intern(key), Object::Name(doc.intern(value)));
    }
    if Standard14::built_in_encoding_of(base_font).is_none() {
        let encoding = encoding.unwrap_or(Object::Name(doc.intern(b"WinAnsiEncoding")));
        dict.insert(doc.intern(b"Encoding"), encoding);
    }
    let font = crate::font::read_in(doc, &dict);
    Rc::new(Coded {
        codes: Codes::Bytes(codes_of(&font, None, typed), 1.0),
        held: Held {
            name: name.to_vec(),
            resource: Object::Dict(dict.clone()),
            dict,
            font: Rc::new(font),
            said: Said::default(),
        },
    })
}

/// The characters of the standard Latin set (Annex D.2) that WinAnsiEncoding has no
/// code for, by the names every standard text face has a glyph under.
const LATIN: [&[u8]; 13] = [
    b"Lslash",
    b"lslash",
    b"dotlessi",
    b"fi",
    b"fl",
    b"fraction",
    b"minus",
    b"breve",
    b"caron",
    b"dotaccent",
    b"hungarumlaut",
    b"ogonek",
    b"ring",
];

/// The encoding that gives [`LATIN`] codes, from one up.
pub(super) fn latin(doc: &dyn Resolve) -> Object {
    let mut differences = vec![Object::Int(1)];
    differences.extend(LATIN.map(|name| Object::Name(doc.intern(name))));
    let mut encoding = Dict::new();
    encoding.insert(doc.intern(b"Type"), Object::Name(doc.intern(b"Encoding")));
    encoding.insert(doc.intern(b"Differences"), Object::Array(differences));
    Object::Dict(encoding)
}

/// A registered character collection (9.7.3), and the font named where the text is
/// drawn in one of its fonts and the file embeds none.
pub(super) struct Collection {
    pub(super) ordering: &'static str,
    /// The supplement its CMaps are of.
    supplement: i64,
    /// What its Unicode CMaps' names start with.
    cmaps: &'static str,
    base_font: &'static [u8],
}

pub(super) const JAPAN: usize = 0;
pub(super) const GB: usize = 1;
pub(super) const CNS: usize = 2;
pub(super) const KOREA: usize = 3;

pub(super) const COLLECTIONS: [Collection; 4] = [
    Collection {
        ordering: "Japan1",
        supplement: 7,
        cmaps: "UniJIS",
        base_font: b"HeiseiMin-W3",
    },
    Collection {
        ordering: "GB1",
        supplement: 6,
        cmaps: "UniGB",
        base_font: b"STSong-Light",
    },
    Collection {
        ordering: "CNS1",
        supplement: 7,
        cmaps: "UniCNS",
        base_font: b"MSung-Light",
    },
    Collection {
        ordering: "Korea1",
        supplement: 1,
        cmaps: "UniKS",
        base_font: b"HYSMyeongJo-Medium",
    },
];

impl Collection {
    /// Its CMap from `form` of Unicode, along a line, in a build that has it.
    fn cmap(&self, form: &str) -> Option<CMap> {
        let name = format!("{}-{form}-H", self.cmaps);
        CMap::predefined(name.as_bytes()).filter(|cmap| !cmap.is_approximate())
    }
}

/// A font of a registered character collection that the file does not embed, for the
/// characters that are an em wide in every one.
struct Registered {
    name: Vec<u8>,
    collection: &'static Collection,
    cmap: CMap,
    said: Said,
}

/// The font of [`COLLECTIONS`]'s `collection`, or `None` in a build that does not have
/// the collection's CMaps.
pub(super) fn registered(name: &[u8], collection: usize) -> Option<Rc<dyn Face>> {
    let collection = COLLECTIONS.get(collection)?;
    Some(Rc::new(Registered {
        name: name.to_vec(),
        cmap: collection.cmap("UTF16")?,
        collection,
        said: Said::default(),
    }))
}

impl Registered {
    /// `c` as its UTF-16BE code units, where the collection has a wide character
    /// for them.
    fn code_of(&self, c: char) -> Option<Code> {
        if !matches!(east_asian_width(c), Eaw::W | Eaw::F) {
            return None;
        }
        let (units, count) = utf16_of(c);
        let code = units
            .iter()
            .take(usize::from(count))
            .fold(0, |code, byte| code << 8 | u32::from(*byte));
        self.cmap.cid(code).filter(|cid| *cid != 0)?;
        Some(Code {
            code,
            bytes: count,
            advance: 1000.0,
        })
    }
}

impl Face for Registered {
    fn name(&self) -> &[u8] {
        &self.name
    }

    fn draws(&self, cluster: &str) -> bool {
        codes_for(cluster, Level::LTR, &|c| self.code_of(c)).is_some()
    }

    fn set(&self, text: &str, run: &Run, _size: f64) -> Option<ShapedLine> {
        set_by_codes(text, run, &|c| self.code_of(c))
    }

    fn width(&self, _code: u32) -> f64 {
        1000.0
    }

    fn reads(&self, code: u32) -> String {
        self.said.of(code)
    }

    fn keep(&self, glyph: &Placed, says: &str) {
        self.said.keep(glyph, says);
    }

    fn resource(&self, doc: &dyn Resolve, objects: &mut Objects) -> Object {
        let name = |bytes: &[u8]| Object::Name(doc.intern(bytes));
        let string = |text: &str| Object::String(PdfString::literal(text.as_bytes().to_vec()));
        let base_font = name(self.collection.base_font);
        // Table 122's metrics, each at an ideograph's em box: the font is one the
        // reader has, and these are what every one of the collection's fonts is about.
        let descriptor = objects.dict(
            doc,
            &[
                (b"Type", name(b"FontDescriptor")),
                (b"FontName", base_font.clone()),
                (b"Flags", Object::Int(4)),
                (
                    b"FontBBox",
                    Object::Array([0, -120, 1000, 880].map(Object::Int).to_vec()),
                ),
                (b"ItalicAngle", Object::Int(0)),
                (b"Ascent", Object::Int(880)),
                (b"Descent", Object::Int(-120)),
                (b"CapHeight", Object::Int(700)),
                (b"StemV", Object::Int(80)),
            ],
        );
        let system = dictionary(
            doc,
            &[
                (b"Registry", string("Adobe")),
                (b"Ordering", string(self.collection.ordering)),
                (b"Supplement", Object::Int(self.collection.supplement)),
            ],
        );
        let descendant = objects.dict(
            doc,
            &[
                (b"Type", name(b"Font")),
                (b"Subtype", name(b"CIDFontType0")),
                (b"BaseFont", base_font.clone()),
                (b"CIDSystemInfo", Object::Dict(system)),
                (b"FontDescriptor", Object::Ref(descriptor)),
                (b"DW", Object::Int(1000)),
            ],
        );
        let encoding = format!("{}-UTF16-H", self.collection.cmaps);
        let font = dictionary(
            doc,
            &[
                (b"Type", name(b"Font")),
                (b"Subtype", name(b"Type0")),
                (b"BaseFont", base_font),
                (b"Encoding", name(encoding.as_bytes())),
                (
                    b"DescendantFonts",
                    Object::Array(vec![Object::Ref(descendant)]),
                ),
            ],
        );
        self.said.over(doc, font, &self.cmap.codespaces(), objects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the glyphs of `cluster` go at `level` in a font of `has`, each character of
    /// it its own code and 500 wide, or 300 for a mark, and how far they take the line.
    fn placed(cluster: &str, level: Level, has: &str) -> Option<(Vec<(char, f64)>, f64)> {
        let code_of = |c: char| {
            has.contains(c).then(|| Code {
                code: u32::from(c),
                bytes: 2,
                advance: if is_mark(c) { 300.0 } else { 500.0 },
            })
        };
        let line = codes_for(cluster, level, &code_of)?;
        let glyphs = line
            .glyphs
            .iter()
            .map(|glyph| (char::from_u32(glyph.code).expect("a character"), glyph.x))
            .collect();
        Some((glyphs, line.advance))
    }

    /// A cluster asked for by its characters: as the one it is equivalent to, or its base
    /// and what goes over it and beside it; a space as wide as it is and a hyphen, by the
    /// codes of the two every font has; and nothing where only shaping says what is drawn.
    #[test]
    fn a_cluster_is_drawn_by_its_characters_codes() {
        for (cluster, has, want) in [
            (
                "e\u{301}",
                "\u{E9}e\u{301}",
                Some((vec![('\u{E9}', 0.0)], 500.0)),
            ),
            // Over the middle of a base 500 wide, each a mark 300 wide.
            (
                "e\u{323}\u{301}",
                "e\u{301}\u{323}",
                Some((
                    vec![('e', 0.0), ('\u{323}', 100.0), ('\u{301}', 100.0)],
                    500.0,
                )),
            ),
            ("e\u{301}", "e", None),
            // A vowel sign after its consonant, and one before it.
            (
                "\u{915}\u{93E}",
                "\u{915}\u{93E}",
                Some((vec![('\u{915}', 0.0), ('\u{93E}', 500.0)], 800.0)),
            ),
            ("\u{915}\u{93F}", "\u{915}\u{93F}", None),
            // Three jamo are one syllable, and no three glyphs.
            (
                "\u{1112}\u{1161}\u{11AB}",
                "\u{D55C}",
                Some((vec![('\u{D55C}', 0.0)], 500.0)),
            ),
            ("\u{1112}\u{1161}\u{11AB}", "\u{1112}\u{1161}\u{11AB}", None),
            // What a zero width joiner joins, and what it is in the way of nothing.
            (
                "\u{1F469}\u{200D}\u{1F4BB}",
                "\u{1F469}\u{1F4BB}",
                Some((vec![('\u{1F469}', 0.0), ('\u{1F4BB}', 500.0)], 1000.0)),
            ),
            ("a\u{200D}", "a", Some((vec![('a', 0.0)], 500.0))),
            ("\u{2011}", "-", Some((vec![('-', 0.0)], 500.0))),
            ("\u{A0}", " ", Some((vec![(' ', 0.0)], 500.0))),
            ("\u{2003}", " ", Some((vec![(' ', 0.0)], 1000.0))),
            ("\u{2007}", " 0", Some((vec![(' ', 0.0)], 500.0))),
            ("\u{2007}", " ", None),
            ("\u{628}", "\u{628}", None),
        ] {
            assert_eq!(
                placed(cluster, Level::LTR, has),
                want,
                "{cluster:?} in {has:?}"
            );
        }
        // UAX #9's L4: a bracket faces the way the text around it reads.
        let (mirrored, _) = placed("(", Level::RTL, "()").expect("it is drawn");
        assert_eq!(mirrored, [(')', 0.0)]);
    }

    /// The syllables of Hangul by the arithmetic of the Unicode Standard's §3.12, the
    /// first and the last of it, and no other three characters.
    #[test]
    fn jamo_make_the_syllable_they_spell() {
        for (jamo, want) in [
            (&['\u{1100}', '\u{1161}'][..], Some('\u{AC00}')),
            (&['\u{1100}', '\u{1161}', '\u{11A8}'], Some('\u{AC01}')),
            (&['\u{1112}', '\u{1175}', '\u{11C2}'], Some('\u{D7A3}')),
            (&['\u{AC00}', '\u{11A8}'], Some('\u{AC01}')),
            (&['\u{AC01}', '\u{11A8}'], None),
            (&['\u{AC00}', '\u{1161}'], None),
            (&['\u{1100}'], None),
            (&['\u{1100}', '\u{11A8}'], None),
            (&['\u{1100}', '\u{1161}', '\u{11A7}'], None),
            (&['a', 'b'], None),
        ] {
            assert_eq!(syllable(jamo), want, "{jamo:?}");
        }
    }

    /// A word whose letters join is one unit, and anything else a cluster to a unit.
    #[test]
    fn a_joined_word_is_one_unit() {
        let text = "a\u{308}b \u{628}\u{62A} \u{915}\u{94D}\u{937}c";
        let units: Vec<(usize, &str)> = units(text).collect();
        assert_eq!(
            units,
            [
                (0, "a\u{308}"),
                (3, "b"),
                (4, " "),
                (5, "\u{628}\u{62A}"),
                (9, " "),
                (10, "\u{915}\u{94D}\u{937}"),
                (19, "c"),
            ]
        );
        for (text, simple) in [
            ("plain text, 1 (2)", true),
            ("\u{4E2D}\u{6587}", true),
            ("a\u{308}", false),
            ("\u{5D0}", false),
            ("\u{628}", false),
            ("a\u{AD}b", false),
        ] {
            assert_eq!(is_simple(text), simple, "{text:?}");
        }
    }
}
