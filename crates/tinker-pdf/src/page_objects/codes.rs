//! Text in a font's own codes: each character the code the font says stands for
//! it, read backwards from its `/ToUnicode` or its encoding and checked
//! forwards, with a glyph of its program to draw it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use tinker_pdf_content::FontSource;
use tinker_pdf_cos::{Font, FontKind, ProgramKey};
use tinker_pdf_shape::unicode::default_ignorable;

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

/// How a font shows each text asked of it, looked for once.
pub(super) struct Finds {
    /// Whether what shows it is to draw it as well.
    pub(super) seen: bool,
    found: HashMap<String, Shows>,
}

/// The codes of a font that stand for each text, lowest first.
pub(super) struct Codes {
    font: Arc<Font>,
    standing: BTreeMap<String, Vec<u32>>,
}

/// How a font shows a text.
#[derive(Clone, Debug)]
enum Shows {
    /// By this code, which a string spells by these bytes.
    By(u32, Vec<u8>),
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
        Codes { font, standing }
    }

    /// What `own`, glyphs already shown in the font, show each text by: their
    /// codes come before any other of the font's for what is set beside them.
    pub(super) fn finds(&self, own: &[ShownGlyph], seen: bool) -> Finds {
        let mut found = HashMap::new();
        for glyph in own {
            if !found.contains_key(&glyph.text) {
                if let Some(bytes) = self.spelled(glyph.code, &glyph.text) {
                    found.insert(glyph.text.clone(), Shows::By(glyph.code, bytes));
                }
            }
        }
        Finds { seen, found }
    }

    /// `text` as a string of the font, which is `name` in `resources`: its
    /// [`Codes::piece`]s, one after another.
    ///
    /// # Errors
    ///
    /// The first character the font cannot show, and what it lacks for it.
    pub(super) fn encoded(
        &self,
        text: &str,
        own: &[ShownGlyph],
        seen: bool,
        name: &[u8],
        resources: &PageResources,
    ) -> Result<Vec<u8>, Lacks> {
        let mut finds = self.finds(own, seen);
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
        let Finds { seen, found } = finds;
        let draws = |code, text: &str| self.draws(code, text, *seen, name, resources);
        let mut shows = |text: &str| -> Shows {
            if let Some(shows) = found.get(text) {
                return shows.clone();
            }
            let shows = self.shows(text, draws);
            found.insert(text.to_owned(), shows.clone());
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
            match shows(piece) {
                Shows::By(code, bytes) => {
                    return Ok(Spelled {
                        code,
                        bytes,
                        reads: piece.to_owned(),
                    })
                }
                Shows::NoGlyph if at == 0 => lacks = Lacks::Glyph(first),
                Shows::NoGlyph | Shows::NoCode => {}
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
    /// `draws` it.
    fn shows(&self, text: &str, draws: impl Fn(u32, &str) -> bool) -> Shows {
        let mut shows = Shows::NoCode;
        for code in self.standing.get(text).into_iter().flatten() {
            let Some(bytes) = self.spelled(*code, text) else {
                continue;
            };
            if draws(*code, text) {
                return Shows::By(*code, bytes);
            }
            shows = Shows::NoGlyph;
        }
        shows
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
pub(super) fn marks_nothing(character: char) -> bool {
    character.is_whitespace() || default_ignorable(character)
}
