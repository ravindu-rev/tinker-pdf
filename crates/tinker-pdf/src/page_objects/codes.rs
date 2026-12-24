//! Text in a font's own codes: each character the code the font says stands for
//! it, read backwards from its `/ToUnicode` or its encoding and checked
//! forwards, with a glyph of its program to draw it; and the code of a glyph.

use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::FontSource;
use tinker_pdf_cos::{Font, FontKind, ProgramKey};
use tinker_pdf_shape::unicode::default_ignorable;

use super::clusters::{leans_on_others, stands_otherwise};
use super::own::Program;
use super::ShownGlyph;
use crate::fonts::MAX_MAPPED_CODES;
use crate::resources::PageResources;

/// What a font lacks to show a character by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lacks {
    /// A code that stands for it.
    Code(char),
    /// A glyph to draw any code that does.
    Glyph(char),
}

/// How many characters one code is looked for that stands for them all, as a
/// ligature's does for its letters.
pub(super) const LIGATURE: usize = 8;

/// A code that shows a piece of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spelled {
    pub(super) code: u32,
    /// The bytes a string of the font writes it with.
    pub(super) bytes: Vec<u8>,
    /// What it reads as: the piece.
    pub(super) reads: String,
}

impl Spelled {
    /// Whether word spacing moves the pen after it (9.3.3).
    pub(super) fn takes_word_spacing(&self) -> bool {
        self.code == 32 && self.bytes.len() == 1
    }
}

/// The code glyphs that are shown already show each text by.
pub(super) type ShownBy = HashMap<String, Spelled>;

/// How a font shows each text asked of it, looked for once.
pub(super) struct Finds {
    /// Whether what shows it is to draw it as well.
    pub(super) seen: bool,
    /// What the run a text is set beside shows already, and what the runs around it do.
    beside: ShownBy,
    around: Rc<ShownBy>,
    found: HashMap<String, Shows>,
    /// The program of a font that goes down a column.
    column: Option<Rc<Program>>,
    /// Whether a character of a column is shown by the glyph it has along a line, where
    /// the font has no other for it.
    pub(super) takes_level: bool,
}

impl Finds {
    /// The same of a font that goes down a column, whose program is `column`.
    pub(super) fn down(self, column: Option<Rc<Program>>) -> Finds {
        Finds { column, ..self }
    }

    /// The same, where the runs around the one a text is set beside show what
    /// `around` has, in the same font.
    pub(super) fn among(self, around: Rc<ShownBy>) -> Finds {
        Finds { around, ..self }
    }

    /// What shows `text` already.
    pub(super) fn shown(&self, text: &str) -> Option<&Spelled> {
        self.beside.get(text).or_else(|| self.around.get(text))
    }
}

/// The codes of a font that stand for each text, lowest first.
pub(super) struct Codes {
    font: Arc<Font>,
    standing: BTreeMap<String, Vec<u32>>,
    /// Those of one byte that select each glyph of its program, lowest first.
    selecting: OnceCell<HashMap<u16, Vec<u32>>>,
    /// The one that shows each glyph as each text, once asked.
    showing: RefCell<HashMap<(u16, String), Option<Spelled>>>,
    /// Whether its program is believed, where it says itself which glyph is whose.
    believed: OnceCell<bool>,
    /// How many ems of any other font one of this one is, once worked out.
    pub(super) em: OnceCell<f64>,
}

/// How a font shows a text.
#[derive(Clone, Debug)]
enum Shows {
    /// By this code, which a string spells by these bytes.
    By(u32, Vec<u8>),
    /// By this one, whose glyph is the one for a line, where a column may have another.
    Level(u32, Vec<u8>),
    /// By a code it has no glyph for.
    NoGlyph,
    /// By none.
    NoCode,
}

impl Codes {
    pub(super) fn of(font: Arc<Font>) -> Codes {
        // A composite font's code is a character's only where its `/ToUnicode`
        // says so (9.10.2); a simple font's encoding says so too.
        let codes: Vec<(u32, String)> = if font.kind() == FontKind::Type0 {
            let codes = font.to_unicode_codes(MAX_MAPPED_CODES).into_iter();
            codes
                .filter_map(|code| Some((code, font.to_unicode_text(code)?)))
                .collect()
        } else {
            (0..=0xFF).map(|code| (code, font.text_of(code))).collect()
        };
        let mut standing: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (code, text) in codes {
            if !text.is_empty() {
                standing.entry(text).or_default().push(code);
            }
        }
        Codes {
            font,
            standing,
            selecting: OnceCell::new(),
            showing: RefCell::default(),
            believed: OnceCell::new(),
            em: OnceCell::new(),
        }
    }

    /// Whether the document says what `code` stands for, rather than that a reader has to
    /// take the code of a symbol for a letter.
    pub(super) fn states(&self, code: u32) -> bool {
        self.font.stated_text(code).is_some()
    }

    /// The code `glyphs`, shown in the font already, show each text by: the one most of
    /// them do, or the first of those.
    pub(super) fn shown<'g>(&self, glyphs: impl IntoIterator<Item = &'g ShownGlyph>) -> ShownBy {
        // How often each code shows each text, in the order they first do.
        let mut often: Vec<(&ShownGlyph, usize)> = Vec::new();
        let mut places: HashMap<(&str, u32), usize> = HashMap::new();
        for glyph in glyphs {
            match places.entry((&glyph.text, glyph.code)) {
                Entry::Occupied(place) => often[*place.get()].1 += 1,
                Entry::Vacant(place) => {
                    place.insert(often.len());
                    often.push((glyph, 1));
                }
            }
        }
        let mut shown: HashMap<String, (Spelled, usize)> = HashMap::new();
        for (glyph, times) in often {
            if shown
                .get(&glyph.text)
                .is_some_and(|(_, most)| *most >= times)
            {
                continue;
            }
            if let Some(bytes) = self.spelled(glyph.code, &glyph.text) {
                let spelled = Spelled {
                    code: glyph.code,
                    bytes,
                    reads: glyph.text.clone(),
                };
                shown.insert(glyph.text.clone(), (spelled, times));
            }
        }
        let shown = shown.into_iter().map(|(text, (by, _))| (text, by));
        shown.collect()
    }

    /// What `own`, glyphs already shown in the font, show each text by: their
    /// codes come before any other of the font's for what is set beside them.
    pub(super) fn finds<'g>(
        &self,
        own: impl IntoIterator<Item = &'g ShownGlyph>,
        seen: bool,
    ) -> Finds {
        Finds {
            seen,
            beside: self.shown(own),
            around: Rc::default(),
            found: HashMap::new(),
            column: None,
            takes_level: false,
        }
    }

    /// `text` as a string of the font, which is `name` in `resources`: its
    /// [`Codes::piece`]s, one after another, by what `finds` has for them.
    ///
    /// # Errors
    ///
    /// The first character the font cannot show, and what it lacks for it.
    pub(super) fn encoded(
        &self,
        text: &str,
        mut finds: Finds,
        name: &[u8],
        resources: &PageResources,
    ) -> Result<Vec<u8>, Lacks> {
        let mut pieces = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let piece = self.piece(rest, &mut finds, name, resources)?;
            rest = rest.get(piece.reads.len()..).unwrap_or_default();
            pieces.push(piece);
        }
        let misread = self.misread(&pieces).and_then(|wrong| pieces.get(wrong));
        match misread.and_then(|piece| piece.reads.chars().next()) {
            Some(character) => Err(Lacks::Code(character)),
            None => Ok(pieces.into_iter().flat_map(|piece| piece.bytes).collect()),
        }
    }

    /// The code that shows what `text`, which is of some characters, begins with in
    /// the font, which is `name` in `resources`: its first character by itself, or,
    /// where nothing shows that, as many from it on as one code stands for
    /// together. Each by the code `finds` has for it, or by the lowest that stands
    /// for it and, where it is to be seen, draws it.
    ///
    /// # Errors
    ///
    /// The first character, and what the font lacks for it.
    pub(super) fn piece(
        &self,
        text: &str,
        finds: &mut Finds,
        name: &[u8],
        resources: &PageResources,
    ) -> Result<Spelled, Lacks> {
        let takes_level = finds.takes_level;
        let mut shows = |text: &str| -> Shows {
            if let Some(shown) = finds.shown(text) {
                return Shows::By(shown.code, shown.bytes.clone());
            }
            if let Some(shows) = finds.found.get(text) {
                return shows.clone();
            }
            let seen = finds.seen;
            let draws = |code, text: &str| self.draws(code, text, seen, name, resources);
            let column = finds.column.as_deref().filter(|_| seen);
            let is_level = |code, text: &str| {
                column.is_some_and(|column| self.is_level(code, text, column, name, resources))
            };
            let shows = self.shows(text, draws, is_level);
            finds.found.insert(text.to_owned(), shows.clone());
            shows
        };
        let ends = text.char_indices().map(|(at, c)| at + c.len_utf8());
        let mut ends: Vec<usize> = ends.take(LIGATURE).collect();
        if let Some(longer) = ends.get_mut(1..) {
            longer.reverse();
        }
        let first = text.chars().next().unwrap_or_default();
        let mut lacks = Lacks::Code(first);
        for (at, end) in ends.into_iter().enumerate() {
            let piece = &text[..end];
            let shows = shows(piece);
            let is_level = matches!(shows, Shows::Level(..));
            match shows {
                Shows::By(code, bytes) | Shows::Level(code, bytes) if takes_level || !is_level => {
                    return Ok(Spelled {
                        code,
                        bytes,
                        reads: piece.to_owned(),
                    })
                }
                Shows::NoCode => {}
                _ if at == 0 => lacks = Lacks::Glyph(first),
                _ => {}
            }
        }
        Err(lacks)
    }

    /// Whether any code of the font stands for `character` by itself.
    pub(super) fn has(&self, character: char) -> bool {
        self.standing.contains_key(&*character.to_string())
    }

    /// The characters codes of the font stand for by themselves, each with the lowest
    /// that does.
    pub(super) fn characters(&self) -> impl Iterator<Item = (char, u32)> + '_ {
        self.standing.iter().filter_map(|(text, codes)| {
            let mut characters = text.chars();
            let character = characters.next().filter(|_| characters.next().is_none())?;
            Some((character, *codes.first()?))
        })
    }

    /// The code that shows `glyph` of `program`, which the font, `name` in
    /// `resources`, embeds: of several the one that stands for `text`, or the
    /// lowest. `None` where no code selects it.
    pub(super) fn showing(
        &self,
        glyph: u16,
        text: &str,
        program: &Program,
        name: &[u8],
        resources: &PageResources,
    ) -> Option<Spelled> {
        let mut showing = self.showing.borrow_mut();
        let by = showing.entry((glyph, text.to_owned()));
        by.or_insert_with(|| self.shows_glyph(glyph, text, program, name, resources))
            .clone()
    }

    fn shows_glyph(
        &self,
        glyph: u16,
        text: &str,
        program: &Program,
        name: &[u8],
        resources: &PageResources,
    ) -> Option<Spelled> {
        let code = if self.font.kind() == FontKind::Type0 {
            // 9.7.4.2: by a CFF program's own CIDs, by `/CIDToGIDMap`, or, where the
            // program has no CIDs, by the glyph's number.
            let cids = [
                program.cid(glyph),
                self.font.cid_for_gid(glyph),
                Some(u32::from(glyph)),
            ];
            let standing = self.standing.get(text).into_iter().flatten().copied();
            let codes = cids.into_iter().flatten();
            let codes = codes.filter_map(|cid| Some(self.font.code_for_cid(cid)?.0));
            let drawn = resources.stated_glyphs(name, standing.chain(codes));
            drawn.into_iter().find(|(_, drawn)| *drawn == glyph)?.0
        } else {
            let selecting = self.selecting.get_or_init(|| {
                let mut selecting: HashMap<u16, Vec<u32>> = HashMap::new();
                for (code, glyph) in resources.stated_glyphs(name, 0..=0xFF) {
                    selecting.entry(glyph).or_default().push(code);
                }
                selecting
            });
            let codes = selecting.get(&glyph)?;
            let reads = |code: &&u32| self.font.text_of(**code) == text;
            *codes.iter().find(reads).or_else(|| codes.first())?
        };
        let reads = self.font.text_of(code);
        Some(Spelled {
            code,
            bytes: self.spelled(code, &reads)?,
            reads,
        })
    }

    /// Whether `program`, which the font, `name` in `resources`, embeds, is believed
    /// where it says itself which glyph a character is drawn by: a producer may have
    /// left it saying so of its codes, or of nothing. The characters its codes stand
    /// for say: as many of them or more are drawn by the glyph the program has for them
    /// as are not.
    pub(super) fn believes(
        &self,
        program: &Program,
        name: &[u8],
        resources: &PageResources,
    ) -> bool {
        *self.believed.get_or_init(|| {
            let characters = self.standing.iter().filter_map(|(text, codes)| {
                let mut characters = text.chars();
                let character = characters.next().filter(|_| characters.next().is_none())?;
                Some(codes.iter().map(move |code| (*code, character)))
            });
            let characters: HashMap<u32, char> = characters.flatten().collect();
            let mut codes: Vec<u32> = characters.keys().copied().collect();
            crate::sort::ascending(&mut codes);
            let mut drawn: HashMap<char, Vec<u16>> = HashMap::new();
            for (code, glyph) in resources.stated_glyphs(name, codes) {
                if let Some(character) = characters.get(&code).filter(|_| glyph != 0) {
                    drawn.entry(*character).or_default().push(glyph);
                }
            }
            let (mut alike, mut other) = (0usize, 0usize);
            // One that joins those beside it is drawn by other glyphs than its own as well,
            // and so is one a column has another for.
            let down = FontSource::is_vertical(resources, name);
            let has_others = |c: char| leans_on_others(c, false) || down && stands_otherwise(c);
            for (character, glyphs) in drawn {
                let says = program.glyph_for(character);
                if says.is_some_and(|says| glyphs.contains(&says)) {
                    alike += 1;
                } else if says.is_none() || !has_others(character) {
                    other += 1;
                }
            }
            alike >= other
        })
    }

    /// The first of `pieces` a reader does not read where they are written one after
    /// another, by its place: each reads as itself alone, and one of a CMap whose
    /// codes are of several lengths may read otherwise beside another.
    pub(super) fn misread<'p>(
        &self,
        pieces: impl IntoIterator<Item = &'p Spelled> + Clone,
    ) -> Option<usize> {
        let bytes = pieces.clone().into_iter().flat_map(|piece| &piece.bytes);
        let mut read = self
            .font
            .decode(&bytes.copied().collect::<Vec<u8>>())
            .into_iter();
        let mut pieces = pieces.into_iter();
        pieces.position(|piece| read.next().is_none_or(|read| read.code != piece.code))
    }

    /// How the font shows `text`: by the lowest code that stands for it and
    /// `draws` it, and by one that `is_level` only where there is no other.
    fn shows(
        &self,
        text: &str,
        draws: impl Fn(u32, &str) -> bool,
        is_level: impl Fn(u32, &str) -> bool,
    ) -> Shows {
        let mut shows = Shows::NoCode;
        for code in self.standing.get(text).into_iter().flatten() {
            let Some(bytes) = self.spelled(*code, text) else {
                continue;
            };
            let found = match (draws(*code, text), &shows) {
                (true, _) if !is_level(*code, text) => return Shows::By(*code, bytes),
                (_, Shows::Level(..)) => continue,
                (true, _) => Shows::Level(*code, bytes),
                (false, _) => Shows::NoGlyph,
            };
            shows = found;
        }
        shows
    }

    /// Whether `code` draws `text` by the glyph `program` has for it along a line, where a
    /// column may have another.
    fn is_level(
        &self,
        code: u32,
        text: &str,
        program: &Program,
        name: &[u8],
        resources: &PageResources,
    ) -> bool {
        let mut characters = text.chars();
        let only = characters.next().filter(|_| characters.next().is_none());
        let Some(only) = only.filter(|c| stands_otherwise(*c)) else {
            return false;
        };
        let drawn = resources.stated_glyphs(name, [code]);
        let mut drawn = drawn.into_iter();
        drawn.any(|(_, glyph)| program.is_plain(only, glyph))
    }

    /// The bytes a string writes `code` with, which read forwards are that code
    /// and stand for `text`; `None` where no bytes do.
    fn spelled(&self, code: u32, text: &str) -> Option<Vec<u8>> {
        let bytes = code.to_be_bytes();
        let longest = match self.font.kind() {
            FontKind::Type0 => bytes.len(),
            _ => 1,
        };
        (1..=longest)
            .map(|length| bytes.split_at(bytes.len() - length))
            .filter(|(dropped, _)| dropped.iter().all(|byte| *byte == 0))
            .find(|(_, spelled)| {
                // Twice, since a code cut short at the end of a string can read
                // as one of fewer bytes.
                let twice = self.font.decode(&spelled.repeat(2));
                let reads = twice.iter().all(|r| r.code == code && r.text == text);
                twice.len() == 2 && reads
            })
            .map(|(_, spelled)| spelled.to_vec())
    }

    /// Whether the font draws `text` by `code`: by a procedure, whatever the
    /// rendering mode (9.3.6), or by a glyph of its own program, which one of
    /// nothing to see need not mark. A run that is not to be `seen` needs none,
    /// and a font with no program is drawn by whatever face its reader has.
    fn draws(
        &self,
        code: u32,
        text: &str,
        seen: bool,
        name: &[u8],
        resources: &PageResources,
    ) -> bool {
        if self.font.kind() == FontKind::Type3 {
            return FontSource::type3_glyph(resources, name, code).is_some();
        }
        let Some(program) = self.font.program().filter(|_| seen) else {
            return true;
        };
        let id = FontSource::font_id(resources, name);
        let Some(selected) = resources.selection(id, code) else {
            return false;
        };
        // The code taken for the glyph where nothing says which it selects, as
        // 9.6.6.4 leaves a reader to, says nothing of a character. Where the
        // font says what the code stands for, that is the glyph it meant.
        let meant = u32::from(selected.glyph) == code
            && self.font.to_unicode_text(code).as_deref() == Some(text);
        let has = match program.key {
            // A Type 1 program numbers its glyphs as it lists them, `.notdef`
            // among them, and names every one it has.
            ProgramKey::FontFile => selected.stated,
            // Glyph 0 of any other is the one for what it does not have.
            _ => selected.glyph != 0 && (selected.stated || meant),
        };
        let marks = || FontSource::glyph_ink(resources, name, code).is_some();
        has && (text.chars().all(marks_nothing) || marks())
    }
}

/// Whether a character has nothing to see.
pub(crate) fn marks_nothing(character: char) -> bool {
    character.is_whitespace() || default_ignorable(character)
}
