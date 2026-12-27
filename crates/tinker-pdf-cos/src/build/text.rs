//! The fonts text is set in, and the runs drawn in them (9.6, 9.7).
//!
//! A shaped line is glyphs of a face, by index, and the text each stands for.
//! A document shows them in one of two fonts over the one program, which a
//! caller asks for in this order:
//!
//! - **a simple font** ([`DocumentBuilder::simple_text_font`]), whose codes
//!   are one byte. A reader finds the glyph of a code by a glyph *name*
//!   (9.6.5), so it holds the glyphs a name reaches: over TrueType outlines
//!   those of the characters the Adobe Glyph List names, through the face's
//!   `cmap`, and over a CFF those its charset names. Latin, Greek and Cyrillic
//!   text is of such glyphs, ligatures and small alphabets among them;
//! - **a composite font** under `/Identity-H`
//!   ([`DocumentBuilder::text_font`]), whose two-byte codes are the glyphs'
//!   own numbers, for everything else.
//!
//! The two embed one program between them, cut down to what both draw. A CJK
//! font may be named and not embedded instead ([`super::CjkFont`]).
//!
//! Which code draws which glyph is decided as a run is drawn and never after,
//! so a content stream written early is right however much is drawn later. The
//! rest — `/Widths` or `/W`, the encoding, `/ToUnicode` and the program — is
//! written at `finish`, once every code is known.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;
use std::sync::Arc;

use tinker_pdf_font::{agl, base_char, base_glyph_name, glyph_name_text, BaseEncoding};

use super::{
    number, open_stated, to_unicode_stream, ArchivalPart, Dict, DocumentBuilder, Figures,
    FontProgram, Glyph, Name, ObjRef, Object, PdfString, PlacedGlyph, StatedGlyphs, StreamData,
    ENTRIES_PER_SECTION, NONSYMBOLIC, ONE_BYTE_CODES,
};

/// Whether two programs are one: the same `Arc`, or the same bytes.
pub(super) fn same_program(one: &Arc<[u8]>, other: &Arc<[u8]>) -> bool {
    Arc::ptr_eq(one, other) || one == other
}

/// A glyph's advance as `/Widths` and `/W` state it for a font text is set
/// in: to a thousandth of a thousandth of an em, so that a line's pen is
/// where its shaper put it and needs no correction from glyph to glyph.
pub(super) fn text_width(width: f64) -> f64 {
    (width * 1000.0).round() / 1000.0
}

/// How a glyph name reaches a glyph of a program.
enum Names {
    /// Over TrueType outlines (9.6.5.4): the character the Adobe Glyph List
    /// gives the name, through the `(3,1)` `cmap` subtable. Each glyph with
    /// each character the subtable maps to it, in order.
    ByCharacter(Vec<(u16, char)>),
    /// Over a CFF that names its glyphs (9.6.5.2): the name in its charset.
    ByCharset,
    /// Not at all: a CID-keyed CFF gives its glyphs numbers, and a face
    /// without that subtable is one two readers need not agree on.
    Never,
}

impl Names {
    fn of(program: &FontProgram<'_>) -> Names {
        match program {
            FontProgram::TrueType(sfnt) => {
                let Some(mapped) = sfnt.windows_char_map() else {
                    return Names::Never;
                };
                // A face may map a character elsewhere in another subtable,
                // which another reader may ask first.
                let mut glyphs: Vec<(u16, char)> = mapped
                    .into_iter()
                    .filter(|(c, glyph)| sfnt.glyph_for_char(*c) == Some(*glyph))
                    .map(|(c, glyph)| (glyph, c))
                    .collect();
                crate::sort::ascending(&mut glyphs);
                Names::ByCharacter(glyphs)
            }
            FontProgram::OpenType(_, cff) | FontProgram::Bare(cff) if !cff.is_cid() => {
                Names::ByCharset
            }
            FontProgram::OpenType(..) | FontProgram::Bare(_) => Names::Never,
        }
    }
}

/// The code `WinAnsiEncoding` gives `c` (Annex D.2), its name there standing
/// for `c` on the glyph list too. The no-break space and the soft hyphen have
/// none: their codes draw, and are named, the space and the hyphen.
fn win_ansi_code(c: char) -> Option<u8> {
    (b' '..=u8::MAX).find(|code| {
        base_char(BaseEncoding::WinAnsi, *code) == Some(c)
            && base_glyph_name(BaseEncoding::WinAnsi, *code).and_then(agl::character) == Some(c)
    })
}

/// The name `/Differences` calls the glyph of `c` by: one the Adobe Glyph
/// List gives `c`, and `None` where it gives none.
///
/// Of several, the one fonts use: the standard Latin set's (Annex D.2); an
/// accented letter's made with that set's own name for the accent, as
/// `Zdotaccent` is and `Zdot` is not; a Cyrillic letter's, a Hebrew or an
/// Arabic one's `afii` name; and otherwise the shortest, the first of equals.
fn listed_name(c: char) -> Option<&'static str> {
    if let Some(code) = win_ansi_code(c) {
        return base_glyph_name(BaseEncoding::WinAnsi, code);
    }
    let names: Vec<&'static str> = agl::names_of(c).collect();
    let spelled = |name: &&&str| name.ends_with("dotaccent") || name.ends_with("hungarumlaut");
    names
        .iter()
        .find(spelled)
        .or_else(|| names.iter().find(|name| name.starts_with("afii")))
        .or_else(|| names.iter().min_by_key(|name| name.len()))
        .copied()
}

/// What one code of a [`SimpleFont`] draws.
struct SimpleCode {
    glyph: u16,
    /// The text it stands for, never empty.
    text: String,
    /// The glyph name `/Differences` gives it, and `None` for a code
    /// `WinAnsiEncoding` gives this glyph and this text already.
    name: Option<String>,
    /// Its `/Widths` entry.
    width: f64,
}

/// The simple font text in one program is set in
/// ([`DocumentBuilder::simple_text_font`]), held until `finish`.
pub(super) struct SimpleFont {
    program: Arc<[u8]>,
    base_font: Vec<u8>,
    names: Names,
    /// The glyphs no name was found to reach.
    nameless: BTreeSet<u16>,
    /// What each glyph a run gave no text of its own reads as: the character
    /// its name stands for.
    own: BTreeMap<u16, String>,
    /// The resource name and the font's own object, given by the first run
    /// that fits.
    registered: Option<(Vec<u8>, ObjRef)>,
    codes: BTreeMap<u8, SimpleCode>,
    /// The codes of each glyph: one for each text it is drawn for.
    of_glyph: BTreeMap<u16, Vec<u8>>,
    /// The stream a composite font over the same program embedded it in, and
    /// the name it is embedded under.
    embedded: Option<(ObjRef, Vec<u8>)>,
}

impl SimpleFont {
    fn new(base_font: &[u8], program: &Arc<[u8]>) -> SimpleFont {
        SimpleFont {
            program: Arc::clone(program),
            base_font: base_font.to_vec(),
            names: FontProgram::parse(program).map_or(Names::Never, |kind| Names::of(&kind)),
            nameless: BTreeSet::new(),
            own: BTreeMap::new(),
            registered: None,
            codes: BTreeMap::new(),
            of_glyph: BTreeMap::new(),
            embedded: None,
        }
    }

    /// What `glyph` reads as: the text its run gives it, and where that is
    /// none the character its name stands for, once a code was given for it.
    pub(super) fn text_of<'a>(&'a self, glyph: &Glyph<'a>) -> Option<&'a str> {
        if glyph.text.is_empty() {
            return self.own.get(&glyph.id).map(String::as_str);
        }
        Some(glyph.text)
    }

    /// The code that draws `glyph` for what it reads as, where one was given.
    pub(super) fn code_of(&self, glyph: &Glyph<'_>) -> Option<u8> {
        let text = self.text_of(glyph)?;
        self.of_glyph
            .get(&glyph.id)?
            .iter()
            .copied()
            .find(|code| self.codes.get(code).is_some_and(|held| held.text == text))
    }

    /// `glyph`'s code and how far it moves the pen, where it has one.
    pub(super) fn shown(&self, glyph: &Glyph<'_>) -> Option<(Code, f64)> {
        let code = self.code_of(glyph)?;
        Some((Code::one(code), self.codes.get(&code)?.width))
    }

    /// Gives every one of `glyphs` a code for what it reads as, those that
    /// have one keeping it. False, giving none, where one of them does not
    /// fit.
    fn give_codes(&mut self, glyphs: &[Glyph<'_>], part_one: bool) -> bool {
        if matches!(self.names, Names::Never) {
            return false;
        }
        let program = Arc::clone(&self.program);
        let mut kind = None;
        let mut given: Vec<(u8, u16)> = Vec::new();
        for glyph in glyphs {
            if self.code_of(glyph).is_some() {
                continue;
            }
            // Read once, and only where a glyph is new.
            if kind.is_none() {
                kind = FontProgram::parse(&program);
            }
            if glyph.text.is_empty() && !self.own.contains_key(&glyph.id) {
                if let Some(text) = kind.as_ref().and_then(|kind| self.own_text(kind, glyph.id)) {
                    self.own.insert(glyph.id, text);
                    if self.code_of(glyph).is_some() {
                        continue;
                    }
                }
            }
            let found = kind
                .as_ref()
                .and_then(|kind| self.code_for(kind, glyph, part_one));
            let Some((code, held)) = found else {
                for (code, glyph) in given {
                    self.codes.remove(&code);
                    if let Some(codes) = self.of_glyph.get_mut(&glyph) {
                        codes.retain(|held| *held != code);
                    }
                }
                return false;
            };
            given.push((code, held.glyph));
            self.of_glyph.entry(held.glyph).or_default().push(code);
            self.codes.insert(code, held);
        }
        true
    }

    /// The characters `glyph` is drawn for by the face's own account, over
    /// TrueType outlines.
    fn characters(&self, glyph: u16) -> impl Iterator<Item = char> + '_ {
        let glyphs = match &self.names {
            Names::ByCharacter(glyphs) => glyphs.as_slice(),
            Names::ByCharset | Names::Never => &[],
        };
        let first = glyphs.partition_point(|(id, _)| *id < glyph);
        glyphs
            .iter()
            .skip(first)
            .take_while(move |(id, _)| *id == glyph)
            .map(|(_, c)| *c)
    }

    /// The text the name `glyph` goes by stands for.
    fn own_text(&self, program: &FontProgram<'_>, glyph: u16) -> Option<String> {
        match (&self.names, program) {
            (Names::ByCharset, FontProgram::OpenType(_, cff) | FontProgram::Bare(cff)) => cff
                .glyph_name(glyph)
                .and_then(glyph_name_text)
                .filter(|text| !text.is_empty()),
            _ => self
                .characters(glyph)
                .find(|c| listed_name(*c).is_some())
                .map(String::from),
        }
    }

    /// A code for `glyph`, which has none for its text yet, and what it
    /// draws; `None` where it takes none.
    ///
    /// The code `WinAnsiEncoding` gives the text, where that code is free and
    /// its name reaches the glyph: Latin text is then its own codes, and 32
    /// the space alone, which 9.3.3 word-spaces whatever is drawn there.
    /// Otherwise any free code but 0 under a name of its own — which ISO
    /// 19005-1 6.3.7 lets no TrueType font have (`part_one`). A character
    /// asks for the one in the upper half its low seven bits are, so the
    /// letters of an alphabet are codes in a row as they are characters in a
    /// row, and `/ToUnicode` says what they read as in a line.
    fn code_for(
        &mut self,
        program: &FontProgram<'_>,
        glyph: &Glyph<'_>,
        part_one: bool,
    ) -> Option<(u8, SimpleCode)> {
        if glyph.id == 0 || self.nameless.contains(&glyph.id) {
            return None;
        }
        let text = self.text_of(glyph)?.to_owned();
        let width = text_width(program.width(glyph.id)?);
        let mut characters = text.chars();
        let alone = characters.next().filter(|_| characters.next().is_none());
        let (own, name) = match (&self.names, program) {
            (Names::ByCharacter(glyphs), _) => {
                let alone = alone.filter(|c| glyphs.binary_search(&(glyph.id, *c)).is_ok());
                let name = if part_one {
                    None
                } else {
                    alone
                        .into_iter()
                        .chain(self.characters(glyph.id))
                        .find_map(listed_name)
                        .map(str::to_owned)
                };
                (alone.and_then(win_ansi_code), name)
            }
            (Names::ByCharset, _) => {
                let name = program.charset_name(glyph.id)?;
                let own = alone
                    .and_then(win_ansi_code)
                    .filter(|code| base_glyph_name(BaseEncoding::WinAnsi, *code) == Some(name));
                (own, Some(name.to_owned()))
            }
            _ => return None,
        };
        let free = |code: &u8| !self.codes.contains_key(code);
        let (code, name) = match own.filter(free) {
            Some(code) => (code, None),
            None => {
                let Some(name) = name else {
                    if !part_one {
                        self.nameless.insert(glyph.id);
                    }
                    return None;
                };
                // Past the ASCII codes first, which Latin text beside this
                // asks for by its own.
                let code = alone
                    .map(|c| (u32::from(c) & 0x7F | 0x80) as u8)
                    .into_iter()
                    .chain(128..=u8::MAX)
                    .chain(1..b' ')
                    .chain([127])
                    .chain(b' ' + 1..127)
                    .find(free)?;
                (code, Some(name))
            }
        };
        let held = SimpleCode {
            glyph: glyph.id,
            text,
            name,
            width,
        };
        Some((code, held))
    }

    /// Whether the font is one of the document's, over `program`, whose
    /// stream a composite font has not embedded yet.
    pub(super) fn wants(&self, program: &Arc<[u8]>) -> bool {
        self.registered.is_some() && self.embedded.is_none() && same_program(&self.program, program)
    }

    /// Every glyph a code draws.
    pub(super) fn glyphs(&self) -> impl Iterator<Item = u16> + '_ {
        self.codes.values().map(|held| held.glyph)
    }

    /// Records the stream its program is embedded in, and under which name.
    pub(super) fn set_embedded(&mut self, file: ObjRef, base_font: &[u8]) {
        self.embedded = Some((file, base_font.to_vec()));
    }
}

/// The sections of a `/ToUnicode` CMap that give `codes`, in ascending order,
/// the text each reads as (9.10.3): codes in a row that read as characters in
/// a row in one `bfrange`, and every other code by itself.
///
/// A range holds only codes the font gave, so it says of each what a `bfchar`
/// would, and ends where the last byte of what it maps to would wrap.
pub(super) fn unicode_sections<'a>(codes: impl Iterator<Item = (Code, &'a str)>) -> Vec<u8> {
    // Each stretch of codes, and the text of its first.
    let mut stretches: Vec<(Code, Code, Vec<u16>)> = Vec::new();
    for (code, text) in codes {
        let units: Vec<u16> = text.encode_utf16().collect();
        if let Some((first, last, start)) = stretches.last_mut() {
            let reads_on = |on: u8| match (start.split_last(), units.split_last()) {
                (Some((from, same)), Some((to, rest))) => {
                    same == rest
                        && from.checked_add(u16::from(on)) == Some(*to)
                        && from >> 8 == to >> 8
                }
                _ => false,
            };
            if last.on_to(&code) == Some(1) && first.on_to(&code).is_some_and(reads_on) {
                *last = code;
                continue;
            }
        }
        stretches.push((code, code, units));
    }
    let hex = |units: &[u16]| {
        units
            .iter()
            .map(|unit| format!("{unit:04X}"))
            .collect::<String>()
    };
    let code_hex = |code: &Code| {
        code.bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    };
    let mut sections = Vec::new();
    for ranges in [true, false] {
        let of_kind: Vec<&(Code, Code, Vec<u16>)> = stretches
            .iter()
            .filter(|(first, last, _)| (first.bytes() != last.bytes()) == ranges)
            .collect();
        let kind = if ranges { "bfrange" } else { "bfchar" };
        for chunk in of_kind.chunks(ENTRIES_PER_SECTION) {
            sections.extend_from_slice(format!("{} begin{kind}\n", chunk.len()).as_bytes());
            for (first, last, units) in chunk {
                let first = code_hex(first);
                let line = if ranges {
                    format!("<{first}> <{}> <{}>\n", code_hex(last), hex(units))
                } else {
                    format!("<{first}> <{}>\n", hex(units))
                };
                sections.extend_from_slice(line.as_bytes());
            }
            sections.extend_from_slice(format!("end{kind}\n").as_bytes());
        }
    }
    sections
}

/// The bytes of a string that show one glyph.
#[derive(Clone, Copy, Debug)]
pub(super) struct Code {
    bytes: [u8; 4],
    len: u8,
}

impl Code {
    /// A simple font's.
    fn one(code: u8) -> Code {
        Code {
            bytes: [code, 0, 0, 0],
            len: 1,
        }
    }

    /// A composite font's, high byte first (9.7.6.2).
    pub(super) fn two(code: u16) -> Code {
        let [high, low] = code.to_be_bytes();
        Code {
            bytes: [high, low, 0, 0],
            len: 2,
        }
    }

    /// One under a CMap of UTF-16 codes (9.7.5.2 Table 118): `c`'s, a
    /// surrogate pair for a character past U+FFFF.
    pub(super) fn utf16(c: char) -> Code {
        let mut units = [0u16; 2];
        match *c.encode_utf16(&mut units) {
            [high, low] => {
                let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
                Code {
                    bytes: [a, b, c, d],
                    len: 4,
                }
            }
            [unit, ..] => Code::two(unit),
            [] => Code::two(0),
        }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or_default()
    }

    /// How far on `next` is from this code in the range one of 9.7.6.2's
    /// maps, which only the last byte of a code moves along: `None` where it
    /// is in none that holds this one.
    fn on_to(&self, next: &Code) -> Option<u8> {
        let ((last, same), (next, rest)) = (self.bytes().split_last()?, next.bytes().split_last()?);
        (same == rest).then(|| next.checked_sub(*last)).flatten()
    }
}

/// A run of glyphs in a font text is set in, and how each is shown.
pub(super) struct TextRun<'a> {
    pub(super) font: &'a [u8],
    pub(super) size: f64,
    pub(super) matrix: [f64; 6],
    pub(super) glyphs: &'a [PlacedGlyph<'a>],
    /// Each glyph's code, and how far it moves the pen, in thousandths of an
    /// em.
    pub(super) codes: &'a [(Code, f64)],
    pub(super) stated: &'a [StatedGlyphs<'a>],
    pub(super) version: (u8, u8),
}

impl TextRun<'_> {
    /// Writes the run's text object. Codes that follow each other are one
    /// string, and a number stands between two glyphs only where the pen is
    /// not already where the next one goes, to a tenth of a thousandth of an
    /// em: so a line its face neither kerns nor moves is one string.
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        super::begin_text(out, self.font, self.size, self.matrix);
        let mut strings = Strings::default();
        let mut spans = self.stated.iter().peekable();
        // Where the reader's pen is, in unscaled text space, and its rise.
        let mut pen = 0.0f64;
        let mut rise = 0.0f64;
        let glyphs = self.glyphs.iter().zip(self.codes).enumerate();
        for (place, (placed, (code, advance))) in glyphs {
            self.begin_span(out, &mut strings, &mut spans, place);
            if placed.rise != rise {
                strings.write(out);
                rise = placed.rise;
                out.extend_from_slice(format!("{} Ts\n", number(rise)).as_bytes());
            }
            // 9.4.3: the number moves the pen back by that many thousandths
            // of a text space unit, scaled by the size.
            let back = ((pen - placed.x) * 10_000.0 / self.size).round() / 10.0;
            if back != 0.0 {
                strings.move_back(back);
                pen -= back / 1000.0 * self.size;
            }
            strings.show(code.bytes());
            pen += advance / 1000.0 * self.size;
            if spans.next_if(|span| span.glyphs.end == place + 1).is_some() {
                strings.write(out);
                out.extend_from_slice(b"EMC\n");
            }
        }
        strings.write(out);
        if rise != 0.0 {
            // `Ts` is graphics state and outlives `ET`.
            out.extend_from_slice(b"0 Ts\n");
        }
        out.extend_from_slice(b"ET\n");
    }

    /// Opens the span that begins at glyph `place`, where one does.
    fn begin_span(
        &self,
        out: &mut Vec<u8>,
        strings: &mut Strings,
        spans: &mut Peekable<core::slice::Iter<'_, StatedGlyphs<'_>>>,
        place: usize,
    ) {
        if let Some(span) = spans.peek().filter(|span| span.glyphs.start == place) {
            strings.write(out);
            open_stated(out, span.text, self.version);
        }
    }
}

/// What a text object shows next, gathered: strings of codes, and between two
/// of them the number that moves the pen (9.4.3).
#[derive(Default)]
struct Strings {
    /// The `TJ` array's elements before `codes`, as they are written.
    before: Vec<u8>,
    codes: Vec<u8>,
}

impl Strings {
    fn show(&mut self, code: &[u8]) {
        self.codes.extend_from_slice(code);
    }

    fn move_back(&mut self, by: f64) {
        self.end_string();
        self.before.extend_from_slice(number(by).as_bytes());
    }

    fn end_string(&mut self) {
        if !self.codes.is_empty() {
            string(&mut self.before, &self.codes);
            self.codes.clear();
        }
    }

    /// Writes what was gathered: a `Tj` where it is one string, else a `TJ`.
    fn write(&mut self, out: &mut Vec<u8>) {
        if self.before.is_empty() {
            if !self.codes.is_empty() {
                string(out, &self.codes);
                out.extend_from_slice(b" Tj\n");
                self.codes.clear();
            }
            return;
        }
        self.end_string();
        out.push(b'[');
        out.append(&mut self.before);
        out.extend_from_slice(b"] TJ\n");
    }
}

/// `codes` as a literal string (7.3.4.2).
fn string(out: &mut Vec<u8>, codes: &[u8]) {
    out.push(b'(');
    super::literal_codes(out, codes);
    out.push(b')');
}

impl DocumentBuilder {
    /// The simple font this document sets `glyphs` of `program` in, each a
    /// glyph and the text it stands for, where one holds them all (9.6): the
    /// resource name to hand [`DocumentBuilder::glyph_run`] with the same
    /// glyphs, and [`DocumentBuilder::draw_on`].
    ///
    /// [`DocumentBuilder::text_font`]'s other half, for a caller to ask
    /// first. A simple font shows a glyph in one byte where the composite one
    /// takes two, and needs no descendant font; it takes the glyphs a glyph
    /// name reaches, since a name is how its reader finds one (9.6.5). Over
    /// TrueType outlines that is every glyph the `(3,1)` `cmap` subtable maps
    /// from a character on the Adobe Glyph List — Latin, Greek and Cyrillic
    /// letters, the punctuation and signs beside them, the ligatures with a
    /// character of their own — and over a CFF every glyph its charset names.
    /// Latin text keeps the codes `WinAnsiEncoding` gives it; a glyph that
    /// encoding does not have takes a code of its own, named in
    /// `/Differences`, and one drawn for two texts a code for each, so every
    /// code reads as one text in `/ToUnicode`. One given no text — one of the
    /// several glyphs a character is drawn with, or one the shaper put in —
    /// reads as the character its own name stands for, a cedilla as a
    /// cedilla, and its run states what is meant
    /// ([`DocumentBuilder::glyph_run_stated`]).
    ///
    /// Every run in one program is drawn in one simple font, embedded once
    /// with the composite font over the same program and cut down to what
    /// both draw. Its descriptor states the program's own figures (9.8.1
    /// Table 120). An [`ArchivalProfile`](super::ArchivalProfile) of part 1
    /// lets no TrueType font have `/Differences` (6.3.7), so there it takes
    /// only what `WinAnsiEncoding` has.
    ///
    /// `None`, changing nothing, where one of them does not fit: a glyph no
    /// name reaches, `.notdef` among them, and one the font has no code left
    /// for, of the 255 it gives; and for a program that has no names, a
    /// CID-keyed CFF's among them, or is none this builder reads.
    ///
    /// A word in a font that has all of its letters by name, and one that has not:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{DocumentBuilder, Glyph, PlacedGlyph};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program: Arc<[u8]> = std::fs::read(path)?.into();
    /// let word =
    ///     [Glyph { id: 1, text: "A" }, Glyph { id: 4, text: " " }, Glyph { id: 1, text: "A" }];
    /// let mut builder = DocumentBuilder::new();
    /// let font =
    ///     builder.simple_text_font(b"TwoColours", &program, &word).ok_or("it takes two bytes")?;
    ///
    /// let placed = [0.0, 9.6, 13.2].iter().zip(word);
    /// let placed: Vec<PlacedGlyph> =
    ///     placed.map(|(x, glyph)| PlacedGlyph { glyph, x: *x, rise: 0.0 }).collect();
    /// let mut content = Vec::new();
    /// let at = [1.0, 0.0, 0.0, 1.0, 20.0, 40.0];
    /// assert!(builder.glyph_run(&mut content, &font, 12.0, at, &placed));
    /// assert!(String::from_utf8(content)?.contains("(A A)")); // A byte for each.
    ///
    /// let layer = [Glyph { id: 2, text: "" }]; // A part of the A, which has no name.
    /// assert!(builder.simple_text_font(b"TwoColours", &program, &layer).is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn simple_text_font(
        &mut self,
        base_font: &[u8],
        program: &Arc<[u8]>,
        glyphs: &[Glyph<'_>],
    ) -> Option<Vec<u8>> {
        if glyphs.is_empty() {
            return None;
        }
        let part_one = self.is_part_one();
        let at = self
            .simple_fonts
            .iter()
            .position(|font| Arc::ptr_eq(&font.program, program))
            .or_else(|| {
                self.simple_fonts
                    .iter()
                    .position(|font| font.program == *program)
            })
            .unwrap_or_else(|| {
                self.simple_fonts.push(SimpleFont::new(base_font, program));
                self.simple_fonts.len() - 1
            });
        let font = self.simple_fonts.get_mut(at)?;
        // 6.3.7 is a rule of TrueType fonts: a Type 1 font has its names.
        let truetype = matches!(font.names, Names::ByCharacter(_));
        if !font.give_codes(glyphs, part_one && truetype) {
            return None;
        }
        let (resource, font_ref) = match font.registered.clone() {
            Some((resource, font_ref)) => (self.name_of_font(&resource, font_ref, None), font_ref),
            None => {
                let resource = self.text_font_name();
                let font_ref = self.allocate();
                self.name_font(&resource, font_ref, None);
                (resource, font_ref)
            }
        };
        self.simple_fonts.get_mut(at)?.registered = Some((resource.clone(), font_ref));
        Some(resource)
    }

    /// Whether the document is written under a profile of ISO 19005-1.
    fn is_part_one(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|profile| profile.part == ArchivalPart::One)
    }

    /// The simple font text is set in that `resource` stands for.
    pub(super) fn simple_font(&self, resource: &[u8]) -> Option<&SimpleFont> {
        if self.simple_fonts.is_empty() {
            return None;
        }
        let number = self.resources.font(resource)?;
        self.simple_fonts.iter().find(|font| {
            font.registered
                .as_ref()
                .is_some_and(|(_, font_ref)| font_ref.num == number)
        })
    }

    /// How many simple fonts text is set in the document has, which with its
    /// composite ones is where the next one's name starts counting.
    pub(super) fn simple_font_count(&self) -> usize {
        self.simple_fonts
            .iter()
            .filter(|font| font.registered.is_some())
            .count()
    }

    /// Writes the simple fonts text was set in (9.6.2, 9.6.3), after the
    /// composite ones, which have embedded the programs the two share.
    pub(super) fn write_simple_fonts(&mut self) {
        for font in std::mem::take(&mut self.simple_fonts) {
            self.flush();
            let Some((resource, font_ref)) = &font.registered else {
                continue;
            };
            let Some(kind) = FontProgram::parse(&font.program) else {
                continue;
            };
            let entry = kind.file_entry(false);
            let (file, base_font) = match &font.embedded {
                Some((file, base_font)) => (*file, base_font.clone()),
                None => {
                    let mut glyphs = crate::sort::set(font.glyphs());
                    glyphs.insert(0);
                    let (program, base_font) =
                        self.cut_program(resource, &font.base_font, &font.program, &glyphs);
                    let file = self.allocate();
                    self.write_font_file(file, entry, program);
                    (file, base_font)
                }
            };

            let figures = Figures::of(&font.program, NONSYMBOLIC);
            let descriptor = self.simple_descriptor(&kind, &base_font, &figures, file);
            let descriptor_ref = self.allocate();
            self.objects
                .insert(descriptor_ref.num, Object::Dict(descriptor));

            let dict = self.simple_font_dict(&font, &kind, &base_font, descriptor_ref);
            self.objects.insert(font_ref.num, Object::Dict(dict));
        }
    }

    /// The font dictionary of a simple font text was set in.
    fn simple_font_dict(
        &mut self,
        font: &SimpleFont,
        kind: &FontProgram<'_>,
        base_font: &[u8],
        descriptor: ObjRef,
    ) -> Dict {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"Font")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(kind.simple_subtype())),
        );
        dict.insert(
            self.names.intern(b"BaseFont"),
            Object::Name(self.names.intern(base_font)),
        );
        dict.insert(
            self.names.intern(b"FontDescriptor"),
            Object::Ref(descriptor),
        );

        let first = font.codes.keys().next().copied().unwrap_or(0);
        let last = font.codes.keys().next_back().copied().unwrap_or(0);
        dict.insert(
            self.names.intern(b"FirstChar"),
            Object::Int(i64::from(first)),
        );
        dict.insert(self.names.intern(b"LastChar"), Object::Int(i64::from(last)));
        let widths = (first..=last)
            .map(|code| {
                font.codes
                    .get(&code)
                    .map_or(Object::Int(0), |held| Object::Real(held.width))
            })
            .collect();
        dict.insert(self.names.intern(b"Widths"), Object::Array(widths));

        let differences: Vec<(u8, &str)> = font
            .codes
            .iter()
            .filter_map(|(code, held)| Some((*code, held.name.as_deref()?)))
            .collect();
        self.put_encoding(&mut dict, &differences);
        if !differences.is_empty() {
            let texts = font.codes.iter();
            let texts = texts.map(|(code, held)| (*code, held.text.as_str()));
            self.put_to_unicode(&mut dict, texts);
        }
        dict
    }

    /// The descriptor of a simple font over `kind`, whose program is `file`
    /// (9.8).
    pub(super) fn simple_descriptor(
        &mut self,
        kind: &FontProgram<'_>,
        base_font: &[u8],
        figures: &Figures,
        file: ObjRef,
    ) -> Dict {
        let (key, _) = kind.file_entry(false);
        let mut descriptor = self.font_descriptor(base_font, figures, Some((key, file)));
        if let Some(names) = self.char_set(kind) {
            descriptor.insert(
                self.names.intern(b"CharSet"),
                Object::String(PdfString::literal(names)),
            );
        }
        descriptor
    }

    /// Puts `/Encoding` in a simple font's dictionary: `WinAnsiEncoding`, and
    /// `differences`, ascending, where some of its codes go by a name of their
    /// own (9.6.5.1).
    pub(super) fn put_encoding(&mut self, dict: &mut Dict, differences: &[(u8, &str)]) {
        let win_ansi = Object::Name(self.names.intern(b"WinAnsiEncoding"));
        let key = self.names.intern(b"Encoding");
        if differences.is_empty() {
            dict.insert(key, win_ansi);
            return;
        }
        // Each number the code the names after it start from.
        let mut array: Vec<Object> = Vec::new();
        let mut next = None;
        for (code, name) in differences {
            if next != Some(*code) {
                array.push(Object::Int(i64::from(*code)));
            }
            array.push(Object::Name(self.names.intern(name.as_bytes())));
            next = code.checked_add(1);
        }
        let mut encoding = Dict::new();
        encoding.insert(self.names.intern(b"BaseEncoding"), win_ansi);
        encoding.insert(self.names.intern(b"Differences"), Object::Array(array));
        dict.insert(key, Object::Dict(encoding));
    }

    /// Puts `/ToUnicode` in a simple font's dictionary: what each of `texts`'
    /// codes, ascending, stands for (9.10.3). A font with `/Differences` has
    /// it, since 9.10.2 reads a code by its name only where the name is of
    /// the standard Latin set or the Symbol font's.
    pub(super) fn put_to_unicode<'t>(
        &mut self,
        dict: &mut Dict,
        texts: impl Iterator<Item = (u8, &'t str)>,
    ) {
        let sections = unicode_sections(texts.map(|(code, text)| (Code::one(code), text)));
        let reference = self.allocate();
        self.objects.insert_stream(
            reference.num,
            StreamData {
                dict: Dict::new(),
                data: to_unicode_stream(&[ONE_BYTE_CODES], &sections),
            },
        );
        dict.insert(self.names.intern(b"ToUnicode"), Object::Ref(reference));
    }

    /// `/CharSet`, which ISO 19005-1 6.3.5 has a Type 1 font's subset list its
    /// glyphs in and PDF 2.0 deprecates (9.8.1 Table 120): the names the
    /// program defines, `.notdef` left out, for a document of that part and
    /// `None` for every other. A subset keeps its face's charset, so its
    /// names are the face's.
    fn char_set(&self, kind: &FontProgram<'_>) -> Option<Vec<u8>> {
        let (FontProgram::OpenType(_, cff) | FontProgram::Bare(cff)) = kind else {
            return None;
        };
        if !self.is_part_one() {
            return None;
        }
        let mut names = Vec::new();
        for glyph in 1..u16::try_from(cff.glyph_count()).unwrap_or(u16::MAX) {
            if let Some(name) = cff.glyph_name(glyph) {
                crate::write::write_name(&mut names, name.as_bytes());
            }
        }
        Some(names)
    }
}

#[cfg(test)]
mod tests {
    use tinker_pdf_font::Sfnt;

    use super::*;
    use crate::build::{ArchivalLevel, ArchivalProfile, DeviceSpace};
    use crate::CosDocument;

    /// A face the font crate commits.
    fn committed(path: &str) -> Arc<[u8]> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-font")
            .join(path);
        std::fs::read(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .into()
    }

    fn sans() -> Arc<[u8]> {
        committed("data/liberation/LiberationSans-Regular.ttf")
    }

    /// Each character of `text` as the glyph `program`'s `cmap` gives it, and
    /// the character it stands for.
    fn glyphs<'a>(program: &[u8], text: &'a str) -> Vec<Glyph<'a>> {
        let sfnt = Sfnt::parse(program).expect("a face");
        text.char_indices()
            .map(|(at, c)| Glyph {
                id: sfnt
                    .glyph_for_char(c)
                    .filter(|id| *id != 0)
                    .unwrap_or_else(|| panic!("{c:?} has a glyph")),
                text: &text[at..at + c.len_utf8()],
            })
            .collect()
    }

    /// `glyphs` one after another by their own advances at `size`.
    fn placed<'a>(program: &[u8], glyphs: &[Glyph<'a>], size: f64) -> Vec<PlacedGlyph<'a>> {
        let kind = FontProgram::parse(program).expect("a program");
        let mut x = 0.0;
        glyphs
            .iter()
            .map(|glyph| {
                let at = PlacedGlyph {
                    glyph: *glyph,
                    x,
                    rise: 0.0,
                };
                x += kind.width(glyph.id).expect("an advance") / 1000.0 * size;
                at
            })
            .collect()
    }

    const AT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 10.0, 20.0];

    /// A document of one page that draws each of `texts` in the simple font
    /// over `program`, and the operators that draw each.
    fn drawn(program: &Arc<[u8]>, texts: &[&str]) -> (CosDocument, Vec<Vec<u8>>) {
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(400.0, 60.0);
        let mut runs = Vec::new();
        for text in texts {
            let glyphs = glyphs(program, text);
            let font = builder
                .simple_text_font(b"Fixture", program, &glyphs)
                .unwrap_or_else(|| panic!("{text:?} fits"));
            assert_eq!(font, b"Text.0", "one font over the program");
            let mut run = Vec::new();
            assert!(builder.glyph_run(&mut run, &font, 12.0, AT, &placed(program, &glyphs, 12.0)));
            assert!(builder.draw_on(&mut page, &run));
            runs.push(run);
        }
        builder.push_page(page);
        let doc = crate::written_support::authored("simple text", builder.finish());
        (doc, runs)
    }

    /// The page's font registered as `name`.
    fn font(doc: &CosDocument, name: &[u8]) -> Dict {
        let pages = crate::pages::collect(doc);
        let resources = pages[0].resources.as_ref().expect("resources");
        dict(doc, &dict(doc, resources, b"Font"), name)
    }

    fn dict(doc: &CosDocument, of: &Dict, key: &[u8]) -> Dict {
        doc.resolve_key(of, doc.intern(key))
            .as_dict()
            .cloned()
            .unwrap_or_else(|| panic!("no /{}", String::from_utf8_lossy(key)))
    }

    /// `/Encoding` spelled: its name, or its base and its `/Differences`.
    fn encoding(doc: &CosDocument, font: &Dict) -> String {
        let spell = |value: &Object| match &*doc.resolve(value) {
            Object::Int(code) => code.to_string(),
            Object::Name(name) => {
                String::from_utf8_lossy(doc.name_bytes(*name).expect("a name").as_ref())
                    .into_owned()
            }
            other => panic!("{other:?} in an encoding"),
        };
        let value = doc.resolve_key(font, doc.intern(b"Encoding"));
        let Some(held) = value.as_dict() else {
            return spell(&value);
        };
        let mut words = vec![spell(&doc.resolve_key(held, doc.intern(b"BaseEncoding")))];
        let differences = doc.resolve_key(held, doc.intern(b"Differences"));
        words.extend(differences.as_array().expect("names").iter().map(spell));
        words.join(" ")
    }

    fn int(doc: &CosDocument, of: &Dict, key: &[u8]) -> Option<i64> {
        doc.resolve_key(of, doc.intern(key)).as_int()
    }

    /// The show operator of a run, between its `Tm` and its `ET`.
    fn shown(run: &[u8]) -> Vec<u8> {
        let at = run
            .windows(4)
            .position(|bytes| bytes == b" Tm\n")
            .expect("a text matrix");
        run[at + 4..].strip_suffix(b"\nET\n").expect("ET").to_vec()
    }

    /// **Latin text is its own codes**, with nothing said beside
    /// `WinAnsiEncoding`; **a letter that encoding does not have takes one of
    /// its own**, named by the glyph list, and then every code says its text.
    /// Either way a run at its face's own advances is one string.
    #[test]
    fn a_letter_past_win_ansi_has_a_code_and_a_name_of_its_own() {
        let program = sans();
        let (doc, runs) = drawn(&program, &["Caf\u{E9} \u{201C}\u{20AC}5\u{201D}"]);
        let latin = font(&doc, b"Text.0");
        assert_eq!(encoding(&doc, &latin), "WinAnsiEncoding");
        assert!(!latin.contains_key(doc.intern(b"ToUnicode")));
        assert_eq!(shown(&runs[0]), b"(Caf\xE9 \x93\x805\x94) Tj");

        let (doc, runs) = drawn(
            &program,
            &["A\u{17C} \u{416}\u{3A9}", "\u{416}\u{20AC}\u{FB01}"],
        );
        let mixed = font(&doc, b"Text.0");
        assert_eq!(
            encoding(&doc, &mixed),
            "WinAnsiEncoding 129 fi 150 afii10024 169 Omegagreek 252 zdotaccent"
        );
        assert_eq!(shown(&runs[0]), b"(A\xFC \x96\xA9) Tj");
        assert_eq!(shown(&runs[1]), b"(\x96\x80\x81) Tj");
        assert_eq!(int(&doc, &mixed, b"FirstChar"), Some(32));
        assert_eq!(int(&doc, &mixed, b"LastChar"), Some(252));
        let widths = doc.resolve_key(&mixed, doc.intern(b"Widths"));
        let widths = widths.as_array().expect("widths");
        assert_eq!(widths.len(), 252 - 32 + 1);
        // A space of 569 units of 2048, to a thousandth of a thousandth.
        assert_eq!(doc.resolve(&widths[0]).as_number(), Some(277.832));
        assert_eq!(doc.resolve(&widths[1]).as_number(), Some(0.0));

        let descriptor = dict(&doc, &mixed, b"FontDescriptor");
        assert_eq!(int(&doc, &descriptor, b"Flags"), Some(NONSYMBOLIC));
        let read = crate::font::read(&doc, &mixed);
        let text: String = [b'A', 0xFC, 0x96, 0xA9, 0x80]
            .iter()
            .map(|code| read.text_of(u32::from(*code)))
            .collect();
        assert_eq!(text, "A\u{17C}\u{416}\u{3A9}\u{20AC}");
    }

    /// **A glyph drawn for two texts has two codes**, each reading as its
    /// own: the no-break space many faces draw with the space's glyph, and a
    /// ligature's letters.
    #[test]
    fn a_glyph_drawn_for_two_texts_has_a_code_for_each() {
        let program = sans();
        let sfnt = Sfnt::parse(&program).expect("a face");
        let glyph = |c: char| sfnt.glyph_for_char(c).expect("a glyph");
        let run = [
            (glyph('a'), "a"),
            (glyph(' '), " "),
            (glyph(' '), "\u{A0}"),
            (glyph('\u{FB01}'), "fi"),
            (glyph('a'), "\u{430}"),
            (glyph('a'), "a"),
        ]
        .map(|(id, text)| Glyph { id, text });
        let mut builder = DocumentBuilder::new();
        let font = builder
            .simple_text_font(b"Fixture", &program, &run)
            .expect("they fit");
        let readings = builder.glyph_readings(&font, &run).expect("the font's");
        let codes: Vec<u8> = readings.iter().map(|reading| reading.code[0]).collect();
        assert_eq!(codes, [b'a', b' ', 0xA0, 128, 0xB0, b'a']);
        for (reading, glyph) in readings.iter().zip(&run) {
            assert_eq!(reading.text, glyph.text);
        }
        assert_eq!(
            builder.decide_glyph_text(&font, glyph('a'), "\u{430}"),
            Some("\u{430}".to_owned())
        );
        assert_eq!(builder.decide_glyph_text(&font, glyph('a'), "b"), None);
    }

    /// **A glyph its run gives no text reads as the character its own name
    /// stands for**, by the code that character has: a letter drawn as a base
    /// and an accent is those two, and a span says which letter they make.
    #[test]
    fn a_glyph_given_no_text_reads_as_its_own_character() {
        let program = sans();
        let run: Vec<Glyph<'_>> = glyphs(&program, "c\u{327}c")
            .into_iter()
            .zip(["", "", "c"])
            .map(|(glyph, text)| Glyph { text, ..glyph })
            .collect();
        let mut builder = DocumentBuilder::new();
        let font = builder
            .simple_text_font(b"Fixture", &program, &run)
            .expect("they fit");
        let read: Vec<(Vec<u8>, String)> = builder
            .glyph_readings(&font, &run)
            .expect("the font's")
            .into_iter()
            .map(|reading| (reading.code, reading.text))
            .collect();
        let (c, cedilla) = (
            (vec![b'c'], "c".to_owned()),
            (vec![0xA7], "\u{327}".to_owned()),
        );
        assert_eq!(read, [c.clone(), cedilla.clone(), c]);
        assert_eq!(
            builder.decide_glyph_text(&font, run[1].id, ""),
            Some(cedilla.1)
        );
        let mut out = Vec::new();
        assert!(builder.glyph_run(&mut out, &font, 12.0, AT, &placed(&program, &run, 12.0)));
        assert_eq!(shown(&out), b"(c\xA7c) Tj");
    }

    /// **What a simple font does not hold is refused whole and changes
    /// nothing**: `.notdef`, a glyph of a character with no name whether or
    /// not it is given a text, and one more glyph than there are codes. What
    /// the font holds already is still drawn in it.
    #[test]
    fn what_fits_no_simple_font_leaves_it_as_it_was() {
        let program = sans();
        let sfnt = Sfnt::parse(&program).expect("a face");
        let mut builder = DocumentBuilder::new();
        let start = glyphs(&program, "ab");
        let none: Option<Vec<u8>> = None;
        // The capital sharp s is on no list of Adobe's.
        let nameless = glyphs(&program, "x\u{1E9E}");
        assert_eq!(
            builder.simple_text_font(b"F", &program, &nameless),
            none,
            "a character with no name"
        );
        assert!(
            builder.resources.fonts.is_empty(),
            "no font for a run that did not fit"
        );
        let font = builder
            .simple_text_font(b"F", &program, &start)
            .expect("letters fit");
        for refused in [
            &[
                start[0],
                Glyph {
                    id: 0,
                    text: "\u{416}",
                },
            ][..],
            &[
                start[0],
                Glyph {
                    text: "",
                    ..nameless[1]
                },
            ],
            &nameless,
            &[],
        ] {
            assert_eq!(builder.simple_text_font(b"F", &program, refused), none);
        }
        assert_eq!(
            builder.glyph_readings(&font, &nameless[..1]),
            None,
            "the letter beside the one refused was given no code"
        );

        // Every character with a name, until the codes run out: 254 beside
        // the space, which alone takes 32.
        let named: String = sfnt
            .windows_char_map()
            .expect("the subtable")
            .into_iter()
            .map(|(c, _)| c)
            .filter(|c| *c > ' ' && listed_name(*c).is_some())
            .collect();
        let named = glyphs(&program, &named);
        let mut texts = BTreeSet::new();
        let distinct: Vec<Glyph<'_>> = named
            .into_iter()
            .filter(|glyph| texts.insert(glyph.text))
            .collect();
        assert!(distinct.len() > 400, "{}", distinct.len());
        let mut builder = DocumentBuilder::new();
        let font = builder
            .simple_text_font(b"F", &program, &distinct[..254])
            .expect("as many as there are codes");
        assert_eq!(
            builder.simple_text_font(b"F", &program, &distinct[..255]),
            none
        );
        assert_eq!(
            builder.simple_text_font(b"F", &program, &glyphs(&program, " ")),
            Some(font.clone()),
            "32 was kept for the space"
        );
        assert_eq!(
            builder.simple_text_font(b"F", &program, &distinct[100..254]),
            Some(font)
        );
    }

    /// **One program serves a simple and a composite font**: one stream,
    /// under one name, cut down to what the two draw between them.
    #[test]
    fn a_simple_and_a_composite_font_embed_one_program() {
        let program = sans();
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(400.0, 60.0);
        for (text, y) in [("plain", 40.0), ("5 \u{20B4}", 20.0)] {
            let glyphs = glyphs(&program, text);
            let font = builder
                .simple_text_font(b"Fixture", &program, &glyphs)
                .or_else(|| builder.text_font(b"Fixture", &program))
                .expect("a font");
            let mut run = Vec::new();
            let at = [1.0, 0.0, 0.0, 1.0, 10.0, y];
            assert!(builder.glyph_run(&mut run, &font, 12.0, at, &placed(&program, &glyphs, 12.0)));
            assert!(builder.draw_on(&mut page, &run));
        }
        builder.push_page(page);
        let doc = crate::written_support::authored("two fonts", builder.finish());
        let simple = dict(&doc, &font(&doc, b"Text.0"), b"FontDescriptor");
        let composite = font(&doc, b"Text.1");
        let descendants = doc.resolve_key(&composite, doc.intern(b"DescendantFonts"));
        let descendant = doc.resolve(&descendants.as_array().expect("one")[0]);
        let composite = dict(
            &doc,
            descendant.as_dict().expect("a font"),
            b"FontDescriptor",
        );
        let file = |descriptor: &Dict| {
            descriptor
                .get(doc.intern(b"FontFile2"))
                .and_then(Object::as_objref)
                .expect("a stream")
        };
        assert_eq!(file(&simple), file(&composite));
        let name = |descriptor: &Dict| descriptor.get(doc.intern(b"FontName")).cloned();
        assert_eq!(name(&simple), name(&composite));
        let embedded = doc
            .stream_decoded(file(&simple))
            .expect("the program decodes");
        assert!(embedded.len() < program.len() / 4);
        // Every glyph either draws has its outline, and no other letter.
        let (cut, whole) = (
            Sfnt::parse(&embedded).expect("a face"),
            Sfnt::parse(&program).expect("a face"),
        );
        for (c, kept) in [('p', true), ('5', true), ('\u{20B4}', true), ('Q', false)] {
            let glyph = whole.glyph_for_char(c).expect("a glyph");
            assert_eq!(
                cut.glyph_box(glyph) == whole.glyph_box(glyph),
                kept,
                "{c:?}"
            );
        }
    }

    /// **ISO 19005-1 lets no TrueType font name a glyph** (6.3.7), so under it
    /// a simple font holds what `WinAnsiEncoding` has and nothing else, which
    /// a later part takes as any document does.
    #[test]
    fn part_one_gives_a_truetype_font_no_names() {
        let program = sans();
        let profile = |part| ArchivalProfile {
            part,
            level: Some(ArchivalLevel::B),
            destination_profile: vec![0; 128],
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: None,
        };
        let letters = glyphs(&program, "Caf\u{E9}");
        let greek = glyphs(&program, "\u{3A9}");
        let twice = [
            letters[0],
            Glyph {
                id: letters[0].id,
                text: "\u{421}",
            },
        ];
        let mut one = DocumentBuilder::archival(profile(ArchivalPart::One));
        assert!(one.simple_text_font(b"F", &program, &letters).is_some());
        assert!(one.simple_text_font(b"F", &program, &greek).is_none());
        assert!(one.simple_text_font(b"F", &program, &twice).is_none());
        let mut two = DocumentBuilder::archival(profile(ArchivalPart::Two));
        assert!(two.simple_text_font(b"F", &program, &greek).is_some());
    }

    /// **A run's pen is moved only where its glyphs are not where the font's
    /// advances put them**: kerning is a number in a `TJ` array, a rise is a
    /// `Ts` between two strings, a span opens and closes between two too, and
    /// nothing the reader could not see is written.
    #[test]
    fn a_run_moves_its_pen_only_where_it_must() {
        let program = sans();
        let run = glyphs(&program, "AVA");
        let mut builder = DocumentBuilder::new();
        let font = builder
            .simple_text_font(b"F", &program, &run)
            .expect("they fit");
        let mut glyphs = placed(&program, &run, 10.0);
        // Moved less than a twentieth of a thousandth of an em: not at all.
        glyphs[1].x += 0.000_4;
        let mut write = |glyphs: &[PlacedGlyph<'_>], stated: &[StatedGlyphs<'_>]| {
            let mut out = Vec::new();
            assert!(builder.glyph_run_stated(&mut out, &font, 10.0, AT, glyphs, stated));
            String::from_utf8(shown(&out)).expect("ASCII")
        };
        assert_eq!(write(&glyphs, &[]), "(AVA) Tj");
        glyphs[1].x -= 0.74;
        glyphs[2].x -= 0.74;
        assert_eq!(write(&glyphs, &[]), "[(A)74(VA)] TJ");
        glyphs[2].rise = 2.5;
        assert_eq!(write(&glyphs, &[]), "[(A)74(V)] TJ\n2.5 Ts\n(A) Tj\n0 Ts");
        glyphs[2].rise = 0.0;
        let stated = [StatedGlyphs {
            glyphs: 1..2,
            text: "W",
        }];
        assert_eq!(
            write(&glyphs, &stated),
            "(A) Tj\n/Span <</ActualText (W)>> BDC\n[74(V)] TJ\nEMC\n(A) Tj"
        );

        // A place no number of the array can name.
        glyphs[2].x = f64::MAX;
        let mut out = Vec::new();
        assert!(!builder.glyph_run(&mut out, &font, 10.0, AT, &glyphs));
        assert!(out.is_empty());
    }

    /// **An alphabet's letters read in a line**: codes in a row that read as
    /// characters in a row are one `bfrange`, which stops at a code the font
    /// did not give, at a text of its own, and where the character's last
    /// byte would wrap.
    #[test]
    fn letters_in_a_row_read_in_one_range() {
        let cmap = |texts: &[(u8, &str)]| {
            let codes = texts.iter().map(|(code, text)| (Code::one(*code), *text));
            String::from_utf8(unicode_sections(codes)).expect("ASCII")
        };
        assert_eq!(
            cmap(&[
                (0x90, "\u{410}"),
                (0x91, "\u{411}"),
                (0x92, "\u{412}"),
                (0x94, "\u{414}"),
                (0x95, "fi"),
                (0x96, "\u{416}"),
                (0x97, "\u{417}"),
                (0x98, "\u{1D49C}"),
            ]),
            "2 beginbfrange\n<90> <92> <0410>\n<96> <97> <0416>\nendbfrange\n\
             3 beginbfchar\n<94> <0414>\n<95> <00660069>\n<98> <D835DC9C>\nendbfchar\n"
        );
        assert_eq!(
            cmap(&[
                (1, "\u{2FF}"),
                (2, "\u{300}"),
                (0xFE, "\u{3FE}"),
                (0xFF, "\u{3FF}"),
            ]),
            "1 beginbfrange\n<FE> <FF> <03FE>\nendbfrange\n\
             2 beginbfchar\n<01> <02FF>\n<02> <0300>\nendbfchar\n"
        );
    }

    /// The name written for a character is one the glyph list gives it, the
    /// one fonts use of several.
    #[test]
    fn a_character_is_called_what_fonts_call_it() {
        for (c, name) in [
            ('A', "A"),
            (' ', "space"),
            ('-', "hyphen"),
            ('\u{B7}', "periodcentered"),
            ('\u{2DC}', "tilde"),
            ('\u{A0}', "nbspace"),
            ('\u{17B}', "Zdotaccent"),
            ('\u{151}', "ohungarumlaut"),
            ('\u{105}', "aogonek"),
            ('\u{3B1}', "alpha"),
            ('\u{44F}', "afii10097"),
            ('\u{5D0}', "afii57664"),
            ('\u{FB01}', "fi"),
        ] {
            assert_eq!(listed_name(c), Some(name), "{c:?}");
            assert_eq!(agl::character(name), Some(c), "{name}");
        }
        for c in ['\u{20BD}', '\u{1E9E}', '\u{2011}', '\u{4E00}'] {
            assert_eq!(listed_name(c), None, "{c:?}");
        }
    }
}
