//! The fonts that a document has for its forms (12.7.2, `/DR`), as faces to set a rich text
//! in: 12.7.3.4 has what a text asks for looked for among them first.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::appearance::codes_of_characters;
use tinker_pdf_cos::font::{self, FontKind, ProgramKey};
use tinker_pdf_cos::form::acro_form_in;
use tinker_pdf_cos::{Dict, Name, Object, Resolve};
use tinker_pdf_font::{face_of, glyph_name_for_char, type1_to_cff, Cff, Sfnt, Type1};

use super::FontStretch;
use crate::fontlist::untagged;
use crate::fonts::{asked_weight, states_italic};
use crate::resources::type1_selection;
use crate::subset::{outlines_of, selected};

/// How many fonts of a form are looked at.
const MOST_FONTS: usize = 256;

/// How far above its baseline and below it a line of a font goes whose document does not
/// say, in ems.
pub(super) const REACH: (f64, f64) = (0.75, 0.25);

/// What a font without a glyph for a character draws it as: a space that holds a line
/// together as a space, and the hyphens as the one that is typed.
const DRAWN_AS: [(char, char); 3] = [('\u{A0}', ' '), ('\u{2010}', '-'), ('\u{2011}', '-')];

/// The fonts of a document's form that have their programs in it.
pub(super) struct FormFonts<'d> {
    doc: &'d dyn Resolve,
    fonts: Vec<FormFont>,
}

/// One of them, as far as its dictionary says what it is.
struct FormFont {
    dict: Dict,
    base_font: String,
    /// What a style may call its family, as [`folded`] has it.
    families: Vec<String>,
    weight: u16,
    italic: bool,
    stretch: FontStretch,
}

/// One of them as a face.
pub(super) struct FormFace {
    /// The name of the font.
    pub(super) name: String,
    pub(super) weight: u16,
    pub(super) italic: bool,
    /// An OpenType font.
    pub(super) program: Vec<u8>,
}

impl<'d> FormFonts<'d> {
    /// Those of `doc`, with the one that its form has as `first` before the others.
    pub(super) fn of(doc: &'d dyn Resolve, first: &[u8]) -> FormFonts<'d> {
        let resources = acro_form_in(doc).map(|form| doc.resolve_key(&form, doc.intern(b"DR")));
        let resources = resources.as_deref().and_then(Object::as_dict);
        let named = resources.map(|resources| doc.resolve_key(resources, doc.intern(b"Font")));
        let named = named.as_deref().and_then(Object::as_dict);
        let mut entries: Vec<(Name, &Object)> = Vec::new();
        entries.extend(
            named
                .into_iter()
                .flat_map(Dict::iter)
                .map(|(name, font)| (*name, font)),
        );
        let first = doc.intern(first);
        crate::sort::by_key(&mut entries, |(name, _)| *name != first);
        let fonts = entries
            .into_iter()
            .take(MOST_FONTS)
            .filter_map(|(_, font)| {
                let font = doc.resolve(font);
                FormFont::of(doc, font.as_dict()?)
            });
        FormFonts {
            doc,
            fonts: fonts.collect(),
        }
    }

    /// The faces of the family that a style calls `family`, those of them that are as wide
    /// as `stretch` or the nearest to it (`css-fonts-4` 5.2), each with the glyphs of
    /// `characters`; and how wide they are.
    pub(super) fn family(
        &self,
        family: &str,
        stretch: FontStretch,
        characters: &BTreeSet<char>,
    ) -> Option<(FontStretch, Vec<FormFace>)> {
        let family = folded(family);
        let of_family = |font: &&FormFont| font.families.contains(&family);
        let mut found: Vec<(FontStretch, FormFace)> = Vec::new();
        for font in self.fonts.iter().filter(of_family) {
            if let Some(program) = self.program(font, characters) {
                let face = FormFace {
                    name: font.base_font.clone(),
                    weight: font.weight,
                    italic: font.italic,
                    program,
                };
                found.push((font.stretch, face));
            }
        }
        let widths = found.iter().map(|(width, _)| *width);
        let nearest = widths.min_by_key(|width| distance(*width, stretch))?;
        found.retain(|(width, _)| *width == nearest);
        let faces = found.into_iter().map(|(_, face)| face).collect();
        Some((nearest, faces))
    }

    /// The program of `font` as a font file that has `characters`, those of them that it
    /// draws, at the glyphs that the document has them drawn by.
    fn program(&self, font: &FormFont, characters: &BTreeSet<char>) -> Option<Vec<u8>> {
        let doc = self.doc;
        let read = font::read_in(doc, &font.dict);
        let embedded = read.program().filter(|_| !read.is_vertical())?;
        let program = doc.stream_decoded(embedded.stream).ok()?;
        let reach = reach_of(doc, &font.dict);
        let codes = codes_of_characters(doc, &read, characters);
        let mut glyphs = Glyphs::default();
        if embedded.key == ProgramKey::FontFile {
            let type1 = Type1::parse(&program)?;
            let converted = type1_to_cff(&program).ok()?;
            for (c, code) in codes {
                let selection = type1_selection(&type1, &read, code);
                let glyph = selection.and_then(|found| {
                    let at = usize::from(found.glyph);
                    converted.glyphs.get(at).copied()
                });
                glyphs.add(c, glyph);
            }
            let cff = Cff::parse(&converted.program)?;
            glyphs.add_named(&cff, characters);
            return face_of(&converted.program, &glyphs.finish(), reach);
        }

        let outlines = outlines_of(&program)?;
        let sfnt = Sfnt::parse(&program);
        // The characters that a program knows its glyphs by: none for one whose `cmap` is of
        // the codes of a font (9.6.6.4).
        let text = sfnt.as_ref().filter(|sfnt| {
            let subtable = sfnt.text_subtable();
            matches!(subtable, Some((0, _) | (3, 1 | 10)))
        });
        let known = |glyphs: &mut Glyphs| {
            if let Some(sfnt) = text {
                for c in characters {
                    glyphs.add(*c, sfnt.glyph_for_char(*c));
                }
            }
        };
        if read.kind() == FontKind::Type0 {
            known(&mut glyphs);
        }
        for (c, code) in codes {
            glyphs.add(c, selected(&outlines, &read, code));
        }
        known(&mut glyphs);
        if let Some(cff) = Cff::parse(&program).filter(|_| sfnt.is_none()) {
            glyphs.add_named(&cff, characters);
        }
        face_of(&program, &glyphs.finish(), reach)
    }
}

/// The glyph of each character that a face has one for.
#[derive(Default)]
struct Glyphs(BTreeMap<char, u16>);

impl Glyphs {
    /// Has `c` be drawn as `glyph`, where it is not as another.
    fn add(&mut self, c: char, glyph: Option<u16>) {
        if let Some(glyph) = glyph.filter(|glyph| *glyph != 0) {
            self.0.entry(c).or_insert(glyph);
        }
    }

    /// Has each of `characters` be drawn as the glyph that `cff` has under its name.
    fn add_named(&mut self, cff: &Cff<'_>, characters: &BTreeSet<char>) {
        if cff.is_cid() {
            return;
        }
        for c in characters {
            let name = glyph_name_for_char(*c);
            self.add(*c, name.and_then(|name| cff.gid_for_name(&name)));
        }
    }

    fn finish(mut self) -> BTreeMap<char, u16> {
        for (c, other) in DRAWN_AS {
            self.add(c, self.0.get(&other).copied());
        }
        self.0
    }
}

impl FormFont {
    /// What `dict`, a font's, says of it; `None` for one whose program its document does not
    /// have.
    fn of(doc: &dyn Resolve, dict: &Dict) -> Option<FormFont> {
        let descriptor = descriptor_of(doc, dict)?;
        let programs = [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"];
        let is_there = |key: &[u8]| descriptor.contains_key(doc.intern(key));
        if !programs.into_iter().any(is_there) {
            return None;
        }
        let text = |key: &[u8]| {
            let value = doc.resolve_key(&descriptor, doc.intern(key));
            let bytes = match &*value {
                Object::String(string) => string.bytes.clone(),
                Object::Name(name) => doc.name_bytes(*name)?.to_vec(),
                _ => return None,
            };
            Some(tinker_pdf_cos::decode_text_string(&bytes))
        };
        let stated = text(b"FontFamily").unwrap_or_default();
        let base_font = match base_font_of(doc, dict) {
            name if name.is_empty() => stated.clone(),
            name => name,
        };
        let families = [&*stated, family_of(&base_font), &*base_font].map(folded);
        let stretch = text(b"FontStretch").and_then(|name| FontStretch::from_name(&name));
        Some(FormFont {
            families: families
                .into_iter()
                .filter(|name| !name.is_empty())
                .collect(),
            weight: asked_weight(doc, dict).unwrap_or(400),
            italic: states_italic(doc, dict),
            stretch: stretch.unwrap_or_default(),
            base_font,
            dict: dict.clone(),
        })
    }
}

/// The descriptor of a font, or of its descendant.
fn descriptor_of(doc: &dyn Resolve, dict: &Dict) -> Option<Dict> {
    let of = |dict: &Dict| {
        let descriptor = doc.resolve_key(dict, Name::FONT_DESCRIPTOR);
        descriptor.as_dict().cloned()
    };
    of(dict).or_else(|| {
        let descendants = doc.resolve_key(dict, Name::DESCENDANT_FONTS);
        of(doc.resolve(descendants.as_array()?.first()?).as_dict()?)
    })
}

/// The name of a font, without a subset's tag.
fn base_font_of(doc: &dyn Resolve, dict: &Dict) -> String {
    let name = doc.resolve_key(dict, Name::BASE_FONT);
    let name = name.as_name().and_then(|name| doc.name_bytes(name));
    untagged(&String::from_utf8_lossy(
        name.as_deref().unwrap_or_default(),
    ))
}

/// How far a line of a font goes above its baseline and below it, as its descriptor says.
fn reach_of(doc: &dyn Resolve, dict: &Dict) -> (f64, f64) {
    let descriptor = descriptor_of(doc, dict).unwrap_or_default();
    let ems = |key: &[u8]| {
        let number = doc.resolve_key(&descriptor, doc.intern(key)).as_number()?;
        Some(number / 1000.0).filter(|ems| ems.abs() > 0.0 && ems.abs() <= 4.0)
    };
    // 9.8.1 has the descent less than nought, and files have it either way.
    match (ems(b"Ascent"), ems(b"Descent")) {
        (Some(above), Some(below)) if above > 0.0 => (above, below.abs()),
        _ => REACH,
    }
}

/// The family that the name of a font is of: `Arial` of `Arial-BoldMT`, and `TimesNewRoman`
/// of `TimesNewRomanPSMT`.
pub(super) fn family_of(base_font: &str) -> &str {
    let family = base_font.split(['-', ',']).next().unwrap_or(base_font);
    let family = family.strip_suffix("MT").unwrap_or(family);
    let family = family.strip_suffix("PS").unwrap_or(family);
    if family.is_empty() {
        base_font
    } else {
        family
    }
}

/// A name as it is compared: its letters and its digits, in small letters.
fn folded(name: &str) -> String {
    let said = name.chars().filter(|c| c.is_alphanumeric());
    said.flat_map(char::to_lowercase).collect()
}

/// How far a face as wide as `there` is from one as wide as `asked`, for the nearest to be
/// the least: the narrower ones come first for what is no wider than usual, and the wider
/// ones for what is.
fn distance(there: FontStretch, asked: FontStretch) -> (bool, u8) {
    let (width, wanted) = (there as u8, asked as u8);
    let wrong_way = if asked <= FontStretch::Normal {
        width > wanted
    } else {
        width < wanted
    };
    (wrong_way, width.abs_diff(wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_family_of_a_font_is_found_in_its_name() {
        for (name, family) in [
            ("Arial-BoldMT", "Arial"),
            ("ArialMT", "Arial"),
            ("Arial,Bold", "Arial"),
            ("TimesNewRomanPSMT", "TimesNewRoman"),
            ("TimesNewRomanPS-BoldItalicMT", "TimesNewRoman"),
            ("MyriadPro-Regular", "MyriadPro"),
            ("Curvy", "Curvy"),
            ("-Odd", "-Odd"),
            ("", ""),
        ] {
            assert_eq!(family_of(name), family, "{name}");
        }
        assert_eq!(folded("Times New Roman"), folded("TimesNewRoman"));
        assert_eq!(folded("'Minion_Pro' 3"), "minionpro3");
    }

    /// `css-fonts-4` 5.2: the nearest on the side that the width asked for is on, and then
    /// the nearest on the other.
    #[test]
    fn the_nearest_width_is_looked_for_on_its_own_side_first() {
        let nearest = |asked, there: &[FontStretch]| {
            let widths = there.iter().copied();
            widths.min_by_key(|width| distance(*width, asked))
        };
        use FontStretch::{Condensed, Expanded, ExtraCondensed, Normal, SemiExpanded};
        let there = [ExtraCondensed, Normal, Expanded];
        assert_eq!(nearest(Condensed, &there), Some(ExtraCondensed));
        assert_eq!(nearest(Normal, &there), Some(Normal));
        assert_eq!(nearest(SemiExpanded, &there), Some(Expanded));
        assert_eq!(nearest(Normal, &[Expanded, Condensed]), Some(Condensed));
        assert_eq!(nearest(Condensed, &[Expanded, Normal]), Some(Normal));
        assert_eq!(nearest(Expanded, &[Condensed, Normal]), Some(Normal));
    }
}
