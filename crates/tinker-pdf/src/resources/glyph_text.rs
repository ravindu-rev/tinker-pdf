//! What a glyph stands for by its outline, in a font a resource scope names
//! (`docs/design/glyph-matching.md`, "How a match reaches extraction"): the
//! glyph a code selects of the font's own program, read as a render draws it,
//! and looked up among the glyphs whose text is known; the reading of a
//! document's own fonts those begin with; and what the correction of one asks
//! of it ("Writing the correction").

use std::collections::BTreeSet;
use std::sync::Arc;

use tinker_pdf_content::OutlineMatch;
use tinker_pdf_cos::{font as cos_font, CosDocument, ObjRef};
use tinker_pdf_font::outline_match::GlyphForm;
use tinker_pdf_font::{Cff, Sfnt, Type1, Type42};

use super::{
    type1_selection, FontProgram, Operation, PageResources, ProgramReading, ScopeFont, Selection,
    Type42Route,
};
use crate::glyph_match::{
    Answer, FaceOutlines, OutlineMatching, OwnGathering, OwnGlyphs, Steps, Texts, GLYPH_STEPS,
};
use crate::outline_matches::MatchedFont;
use crate::{fontlist, fonts, stats};

/// The programs its tests embed, outside the test module so that each path is
/// from this file's own directory.
#[cfg(test)]
#[path = "../../tests/outline_support/mod.rs"]
mod outline_support;
#[cfg(test)]
#[path = "../../tests/postscript_support/mod.rs"]
mod postscript_support;
#[cfg(test)]
#[path = "../../tests/type1_support/mod.rs"]
mod type1_support;
#[cfg(test)]
#[path = "../../tests/type42_support/mod.rs"]
mod type42_support;

/// What reading a font for its known glyphs costs besides its streams, its
/// codes and their glyphs: its dictionary, and what the document's own index
/// holds of it.
const FONT_STEPS: u64 = 1 << 12;

/// The most codes of a composite font read for its known glyphs: every code
/// of two bytes.
const MAX_KNOWN_CODES: usize = 1 << 16;

/// The bytes decoded, or of a text read, in a step.
const BYTES_A_STEP: u64 = 4;

/// The names of a program's and the ranges of a CMap a look-up reads in a
/// step: each is a comparison, where a step of an outline's is arithmetic.
const ENTRIES_A_STEP: u64 = 16;

/// A font's own program — the one the document embeds — read for the glyph a
/// code selects and for that glyph's outline.
pub(super) struct OwnProgram<'p> {
    pub(super) outlines: FaceOutlines<'p>,
    /// The Type 42 program the face is wrapped in, where it is in one, and
    /// the route the font dictionary takes to a glyph of it.
    wrapped: Option<(&'p Type42, Type42Route)>,
    /// The steps reading the program took.
    steps: u64,
}

impl OwnProgram<'_> {
    /// Whether `glyph` is what the program draws for a glyph it does not
    /// hold, which says nothing of the code that selects it.
    fn is_notdef(&self, glyph: u16) -> bool {
        match (&self.outlines, self.wrapped) {
            (FaceOutlines::Type1(type1), _) => type1.glyph_for_name(b".notdef") == Some(glyph),
            (_, Some((type42, _))) => glyph == 0 || glyph == type42.notdef(),
            _ => glyph == 0,
        }
    }

    /// The most steps finding `code`'s text and its glyph takes: a constant,
    /// and the entries looked through for them, of the font's CMaps, and, for
    /// a simple font, of a name-keyed program's names or an sfnt's `cmap`,
    /// which only the program bounds where they are read one by one.
    fn choosing(&self, font: &cos_font::Font, code: u32) -> u64 {
        let simple = font.kind() != cos_font::FontKind::Type0;
        let entries = match &self.outlines {
            _ if !simple => 0,
            // By the code's name, and by the standard encoding's for it.
            FaceOutlines::Cff(cff) => 2 * cff.name_count() as u64,
            FaceOutlines::Type1(type1) => 2 * type1.name_count() as u64,
            // By the code's text, and by the code itself.
            FaceOutlines::Glyf(sfnt) | FaceOutlines::Cff2 { sfnt, .. } => {
                let text = font.text_asked_by(code).chars().next();
                [text, char::from_u32(code)]
                    .into_iter()
                    .flatten()
                    .map(|c| sfnt.glyph_for_char_counted(c).1)
                    .fold(0, u64::saturating_add)
            }
        };
        GLYPH_STEPS + entries.saturating_add(font.lookup_steps()) / ENTRIES_A_STEP
    }
}

impl PageResources {
    /// The font's own program, out of the one read for it: its outlines as a
    /// render draws them where `drawn` — a multiple-master program at the
    /// instance its font names, which is reported — and otherwise as the
    /// program is read. `None` for a substitute's, for a Type 42 program
    /// nothing is read of, and for bytes no reader here takes.
    pub(super) fn own_program<'p>(
        &self,
        program: &'p FontProgram,
        found: &'p ScopeFont,
        drawn: bool,
    ) -> Option<OwnProgram<'p>> {
        if program.substituted {
            return None;
        }
        let bytes = match &program.reading {
            ProgramReading::Bare => program.bytes.as_slice(),
            ProgramReading::Declined => return None,
            ProgramReading::Type42(type42, route) => {
                return Some(OwnProgram {
                    outlines: FaceOutlines::Glyf(Box::new(type42.sfnt()?)),
                    wrapped: Some((type42, *route)),
                    steps: 0,
                })
            }
        };
        let bare = |outlines, steps| OwnProgram {
            outlines,
            wrapped: None,
            steps,
        };
        if let Some(sfnt) = Sfnt::parse(bytes) {
            return FaceOutlines::of_sfnt(sfnt).map(|(outlines, steps)| bare(outlines, steps));
        }
        if let (Some(cff), steps) = Cff::parse_counted(bytes) {
            return Some(bare(FaceOutlines::Cff(Box::new(cff)), steps));
        }
        let type1 = if drawn {
            self.type1_program(found, bytes, false)
        } else {
            found
                .type1_read
                .get_or_init(|| Type1::parse(bytes))
                .as_ref()
        };
        type1.map(|type1| bare(FaceOutlines::Type1(type1), 0))
    }

    /// Which glyph of its own program a code of `font` selects, and on whose
    /// authority; `None` where no route reaches one. `name` is what the scope
    /// names the font by.
    pub(super) fn selected(
        &self,
        own: &OwnProgram<'_>,
        name: &[u8],
        font: &cos_font::Font,
        code: u32,
    ) -> Option<Selection> {
        match (&own.outlines, own.wrapped) {
            (FaceOutlines::Glyf(sfnt), Some((type42, route))) => {
                self.type42_selection(type42, sfnt, route, font, name, code)
            }
            (FaceOutlines::Glyf(sfnt), None) => self.sfnt_selection(sfnt, font, name, code),
            (FaceOutlines::Cff(cff), _) => Some(self.cff_selection(cff, font, name, code)),
            (FaceOutlines::Cff2 { sfnt, cff2 }, _) => {
                self.cff2_selection(sfnt, cff2, font, name, code)
            }
            (FaceOutlines::Type1(type1), _) => type1_selection(type1, font, code),
        }
    }

    /// What the glyph `code` selects in `found` is by its outline: a known
    /// glyph's text, looked up `among` the ones there are; or, for one that
    /// draws nothing and moves the pen, a space, which no known glyph need
    /// say. `None` for a font that embeds no program, for a code that selects
    /// no glyph or `.notdef`, and for a glyph no known one is.
    pub(super) fn read_by_outline(
        &self,
        found: &ScopeFont,
        code: u32,
        among: &OutlineMatching,
        steps: &Steps,
    ) -> Answer {
        let program = self.program(found.id)?;
        let own = self.own_program(&program, found, true)?;
        steps.take(own.steps);
        self.read_glyph(&own, found, code, among, steps)
    }

    /// [`PageResources::read_by_outline`] in the font's program, read.
    fn read_glyph(
        &self,
        own: &OwnProgram<'_>,
        found: &ScopeFont,
        code: u32,
        among: &OutlineMatching,
        steps: &Steps,
    ) -> Answer {
        steps.take(own.choosing(&found.font, code));
        let selected = self.selected(own, &found.name, &found.font, code)?;
        let glyph = selected.glyph;
        if own.is_notdef(glyph) {
            return None;
        }
        let (outline, taken) = own.outlines.read(glyph);
        steps.take(taken);
        let outline = outline?;
        if own.outlines.blank(glyph, &outline) {
            return moves_the_pen(&found.font, code)
                .then(|| (OutlineMatch::Matched, Arc::from(" ")));
        }
        let (form, taken) = GlyphForm::of_counted(&outline, 1.0);
        steps.take(taken);
        let collection = found
            .font
            .character_collection()
            .map(|named| (named.registry.as_str(), named.ordering.as_str()));
        among.look_up(&form?, collection, || own_glyphs(&self.doc), steps)
    }

    /// Whether the document states no text for `code` in a font that embeds
    /// the program its glyphs are drawn from, whose outlines may then say
    /// what they are.
    pub(crate) fn shows_unstated(&self, font_id: u64, code: u32) -> bool {
        self.font_by_id(font_id).is_some_and(|found| {
            !found.type3 && found.font.program().is_some() && found.font.stated_text(code).is_none()
        })
    }

    /// What `look` says of the font `font_id` and its own program, read as a
    /// render draws it; `None` for a Type 3 font, and for one that embeds no
    /// program a reader here takes.
    fn with_program<T>(
        &self,
        font_id: u64,
        look: impl FnOnce(&ScopeFont, &OwnProgram<'_>) -> T,
    ) -> Option<T> {
        let found = self.font_by_id(font_id).filter(|found| !found.type3)?;
        let program = self.program(font_id)?;
        let own = self.own_program(&program, &found, true)?;
        Some(look(&found, &own))
    }

    /// Reads the font `found`, `read` its own program, into `own`: each glyph
    /// a mapping of the font's own gives a code whose text the document
    /// states, with that text.
    fn gather(&self, found: &ScopeFont, read: &OwnProgram<'_>, own: &mut OwnGathering) {
        own.take(read.steps);
        let font = &found.font;
        let codes = match font.kind() {
            cos_font::FontKind::Type0 => font.to_unicode_codes(MAX_KNOWN_CODES),
            _ => (0..=255).collect(),
        };
        let mut texts = Texts::default();
        for code in codes {
            if own.stopped() {
                return;
            }
            own.take(read.choosing(font, code));
            let Some(text) = font.stated_text(code) else {
                continue;
            };
            own.take(text.len() as u64 / BYTES_A_STEP);
            let selected = self
                .selected(read, &found.name, font, code)
                .filter(|selected| selected.stated && !read.is_notdef(selected.glyph));
            if let Some(selected) = selected {
                texts.give(selected.glyph, &text);
            }
        }
        for (glyph, text) in texts {
            if own.stopped() {
                return;
            }
            own.glyph(read.outlines.read(glyph), text);
        }
    }
}

/// Whether showing `code` moves the pen: a glyph that draws nothing and does
/// is a space, and one that does not is no text.
fn moves_the_pen(font: &cos_font::Font, code: u32) -> bool {
    if font.is_vertical() {
        font.vertical_metrics(font.cid_of(code)).2 != 0.0
    } else {
        font.width_of(code).0 > 0.0
    }
}

/// The glyphs of the fonts `doc` embeds whose text it states: every font
/// [`crate::Document::fonts`] lists that is an object of its own and no Type 3
/// font, each read by itself, so nothing one decodes is held while the next
/// is read.
fn own_glyphs(doc: &Arc<CosDocument>) -> OwnGlyphs {
    let listed = fontlist::of_document(doc);
    let mut own = OwnGathering::new(listed.len() < fontlist::MAX_FONTS);
    for font in listed {
        if own.stopped() {
            break;
        }
        let Some(object) = font
            .reference
            .filter(|_| font.program.is_some() && font.kind != cos_font::FontKind::Type3)
        else {
            continue;
        };
        let work = Arc::new(stats::Work::new());
        let op = Operation::new(Some(Arc::clone(&work))).reporting_no_glyphs();
        let scope = PageResources::over(doc, None, None, op);
        scope.with_program(fonts::reserved_id(object), |found, read| {
            scope.gather(found, read, &mut own);
        });
        // Its program and its CMaps, decoded and read.
        own.take(FONT_STEPS + work.stats().bytes_decoded / BYTES_A_STEP);
    }
    own.finish()
}

/// What each of `codes` that the font object `font` of `doc` states no text
/// for reads as by its glyph's outline, looked up `among` the known ones; and
/// whether each was, and among all of them. Once `steps` are spent no code
/// after is read. `None` for a Type 3 font, and for one that embeds no
/// program a reader here takes, whose glyphs have no outline to be read by.
/// `op` is the pass that reads the document, whose programs are decoded once.
pub(crate) fn read_font(
    doc: &Arc<CosDocument>,
    op: &Operation,
    font: ObjRef,
    codes: &BTreeSet<u32>,
    among: &OutlineMatching,
    steps: &Steps,
) -> Option<(MatchedFont, bool)> {
    let scope = PageResources::over(doc, None, None, op.clone());
    scope.with_program(fonts::reserved_id(font), |found, own| {
        steps.take(FONT_STEPS + own.steps);
        let mut read = MatchedFont::default();
        let mut whole = true;
        for &code in codes {
            if steps.spent() {
                whole = false;
                break;
            }
            steps.take(found.font.lookup_steps() / ENTRIES_A_STEP);
            if found.font.stated_text(code).is_some() {
                continue;
            }
            let answer = scope.read_glyph(own, found, code, among, steps);
            // An answer the last steps went into is a search cut short.
            let capped = steps.spent() || matches!(answer, Some((OutlineMatch::Capped, _)));
            whole &= !capped;
            match answer {
                Some((OutlineMatch::Matched, text)) if !capped => {
                    read.texts.insert(code, text.to_string());
                }
                _ => {
                    read.unread.insert(code);
                }
            }
        }
        (read, whole)
    })
}

/// Those of `codes` that select a glyph of another drawing in `after` than in
/// the font object `font` of `doc`, which `after` is but for the text it
/// states: the route to a simple font's glyph may ask its code's text
/// ([`super::simple_glyph_by_cmap`], [`type1_selection`]). Once `steps` are
/// spent no code after is compared. `None` as [`read_font`]'s, and `op` its.
pub(crate) fn drawn_otherwise(
    doc: &Arc<CosDocument>,
    op: &Operation,
    font: ObjRef,
    after: &cos_font::Font,
    codes: &BTreeSet<u32>,
    steps: &Steps,
) -> Option<BTreeSet<u32>> {
    let scope = PageResources::over(doc, None, None, op.clone());
    scope.with_program(fonts::reserved_id(font), |found, own| {
        steps.take(FONT_STEPS + own.steps);
        let glyph = |font: &cos_font::Font, code: u32| {
            let selected = scope.selected(own, &found.name, font, code);
            selected.map(|selected| selected.glyph)
        };
        let drawing = |glyph: Option<u16>| {
            let (outline, taken) = own.outlines.read(glyph?);
            steps.take(taken);
            outline.map(|outline| outline.segments)
        };
        let otherwise = |code: &&u32| {
            steps.take(own.choosing(&found.font, **code) + own.choosing(after, **code));
            if steps.spent() {
                return false;
            }
            let (now, then) = (glyph(&found.font, **code), glyph(after, **code));
            now != then && drawing(now) != drawing(then)
        };
        codes.iter().filter(otherwise).copied().collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use outline_support::{page, stripped, Codes, Font, Under, SANS};
    use tinker_pdf_content::FontSource;

    /// The first page of `bytes`, and its scope.
    fn scope(bytes: Vec<u8>) -> PageResources {
        let document = crate::Document::open(bytes).expect("it opens");
        let page = document.page(0).expect("a page");
        PageResources::new(&page.doc, &page.inner, None)
    }

    /// **What is looked up is the glyph a render draws** (FT-35.4): in every
    /// program a font may embed, by a simple font and by a composite one, the
    /// glyph each code selects and its outline are those a render draws, point
    /// for point, and none where it draws none — a multiple-master program at
    /// the instance its font names among them.
    #[test]
    fn what_is_looked_up_is_the_glyph_a_render_draws() {
        let cff2: &[u8] =
            include_bytes!("../../../tinker-pdf-font/tests/variable/variable-cff2.otf");
        let face = stripped("Type 42, wrapped");
        let sans = |codes| Font::new(codes, Under::FontFile2, face.clone());
        let cff2 = Font::new(Codes::Glyphs, Under::FontFile3("OpenType"), cff2.to_vec());
        let fonts = [
            sans(Codes::Glyphs),
            sans(Codes::Simple("TrueType", None)),
            cff2,
        ];
        let sfnts = outline_support::document(&fonts, &[page(&fonts, &[])]);
        let master = type1_support::content_page(
            "MMType1",
            "TestMM_300_600_",
            &type1_support::multiple_master_program(),
        );
        for (label, bytes, fonts, least) in [
            ("sfnt", sfnts, vec!["F0", "F1", "F2"], 5),
            (
                "CFF, OTTO, by CID and Type 1",
                postscript_support::text_page(),
                vec!["F0", "F1", "F2", "F3"],
                5,
            ),
            (
                "Type 42",
                type42_support::type42_page(SANS),
                vec!["F0", "F1", "F2"],
                90,
            ),
            ("multiple master", master, vec!["F0"], 1),
        ] {
            let scope = scope(bytes);
            for font in fonts {
                let id = scope.font_id(font.as_bytes());
                let found = scope.font_by_id(id).expect("the font reads");
                let program = scope.program(id).expect("it embeds a program");
                let own = scope.own_program(&program, &found, true);
                let own = own.expect("the program reads");
                let mut drawn = 0;
                for code in 0..=300 {
                    let rendered = scope.extract_outline(id, code);
                    let selected = scope.selected(&own, &found.name, &found.font, code);
                    let read = selected.and_then(|by| own.outlines.read(by.glyph).0);
                    drawn += usize::from(rendered.as_ref().is_some_and(crate::glyph_match::draws));
                    assert_eq!(
                        read.map(|outline| outline.segments),
                        rendered.map(|outline| outline.segments),
                        "{label}, {font}, {code}"
                    );
                }
                assert!(drawn >= least, "{label}, {font}: {drawn} glyphs");
            }
        }
    }

    /// **What finding a code's text and its glyph may read through is counted**
    /// (FT-35.4), so a font that makes it dear stops the document's index and
    /// does not hold it up: a `/ToUnicode` whose ranges are out of order, any
    /// of which each code may read, and one that gives each code a text of
    /// many characters.
    #[test]
    fn a_font_dear_to_look_a_code_up_in_takes_as_many_steps() {
        const CODES: u32 = 1_000;
        let taken = |codes: &mut dyn Iterator<Item = u32>, text: &str| {
            let ranges: String = codes
                .map(|code| format!("<{code:04X}> <{code:04X}> <{text}>\n"))
                .collect();
            let mut font = Font::new(Codes::Glyphs, Under::FontFile2, stripped("a"));
            font.sections = format!("{CODES} beginbfrange\n{ranges}endbfrange\n");
            let fonts = [font];
            let scope = scope(outline_support::document(&fonts, &[page(&fonts, &[])]));
            let mut own = OwnGathering::new(true);
            scope.with_program(scope.font_id(b"F0"), |found, read| {
                scope.gather(found, read, &mut own);
            });
            own.taken()
        };
        let in_order = taken(&mut (0..CODES), "0061");
        let out_of_order = taken(&mut (0..CODES).rev(), "0061");
        let more = out_of_order - in_order;
        let least = u64::from(CODES) * (u64::from(CODES) / ENTRIES_A_STEP - 1);
        assert!(more >= least, "{more} steps more, of {least}");
        let long = taken(&mut (0..CODES), &"0061".repeat(201));
        let more = long - in_order;
        let least = u64::from(CODES) * 200 / BYTES_A_STEP;
        assert!(more >= least, "{more} steps more, of {least}");
    }

    /// **A blank glyph is a space where it moves the pen** (FT-35.4), and one
    /// is told from a glyph the program does not hold, whose outline reads as
    /// empty too.
    #[test]
    fn a_blank_glyph_is_told_from_one_that_is_not_there() {
        let face = stripped("a b");
        let sfnt = Sfnt::parse(&face).expect("it parses");
        let count = sfnt.glyph_count().expect("a count");
        let (outlines, _) = FaceOutlines::of_sfnt(sfnt).expect("it draws");
        let blank = |glyph: u16| {
            let (outline, _) = outlines.read(glyph);
            outline.is_some_and(|outline| outlines.blank(glyph, &outline))
        };
        let (space, a) = (outline_support::glyph(' '), outline_support::glyph('a'));
        assert!(blank(space));
        assert!(!blank(a), "it draws something");
        assert!(!blank(count), "it is past the last");
        assert!(!blank(u16::MAX));
    }
}
