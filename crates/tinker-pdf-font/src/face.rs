//! A font program as a font file that text is laid out in by its characters.
//!
//! What a document embeds may be less than a font file (ISO 32000-2 9.9.1). A TrueType
//! program need have no `cmap`, or has one of the codes that the document's strings are
//! written in, since a font dictionary says which glyph each code draws; and a CFF
//! program is outlines alone, with none of the tables that a layout reads. [`face_of`]
//! writes what is missing round what there is, so that a document's own font is a face
//! like any other.

use std::collections::BTreeMap;

use crate::cff::Cff;
use crate::sfnt::Sfnt;
use crate::subset::{assemble, character_map, TAG_CFF, TAG_GLYF, TAG_HEAD};

const CMAP: u32 = u32::from_be_bytes(*b"cmap");
/// A signature is of a whole file, and of no other.
const DSIG: u32 = u32::from_be_bytes(*b"DSIG");
const HHEA: u32 = u32::from_be_bytes(*b"hhea");
const HMTX: u32 = u32::from_be_bytes(*b"hmtx");
const LOCA: u32 = u32::from_be_bytes(*b"loca");
const MAXP: u32 = u32::from_be_bytes(*b"maxp");
/// The version a font of CFF outlines declares.
const OTTO: u32 = u32::from_be_bytes(*b"OTTO");

/// The units an em may be of (ISO/IEC 14496-22, `head`).
const UNITS: std::ops::RangeInclusive<f64> = 16.0..=16384.0;

/// `program`, an sfnt or a CFF by itself, as an OpenType font (ISO/IEC 14496-22) whose
/// `cmap` finds each of `characters` at the glyph it is given with, and no other.
///
/// The tables of an sfnt are kept as they are, and a CFF is the `CFF ` table of a font of
/// its own. What a layout reads beside them is written where it is missing: the units of
/// an em in `head`, the number of the glyphs in `maxp`, their advances in `hmtx`, and in
/// `hhea` how far a line of the letters goes above its baseline and below it, which is
/// `reach`, in ems. The bearings are written as nought, since a CFF outline says itself
/// where it begins.
///
/// A character whose glyph is `.notdef`, or is not in the program, is left out. `None` for
/// bytes that are neither kind of program, for a `glyf` face without the tables that one
/// is to have in a document (ISO 32000-2 9.9.1 Table 124), and where no character is left.
#[must_use]
pub fn face_of(
    program: &[u8],
    characters: &BTreeMap<char, u16>,
    reach: (f64, f64),
) -> Option<Vec<u8>> {
    let sfnt = Sfnt::parse(program);
    let mut tables: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut version = OTTO;
    if let Some(sfnt) = &sfnt {
        version = sfnt.version();
        for tag in sfnt.tags().into_iter().map(u32::from_be_bytes) {
            if let Some(table) = sfnt.table(tag).filter(|_| tag != DSIG) {
                tables.entry(tag).or_insert_with(|| table.to_vec());
            }
        }
    }
    let outlines = match &sfnt {
        Some(sfnt) => sfnt.table(TAG_CFF),
        None => Some(program),
    };
    let cff = outlines.and_then(Cff::parse);
    let glyphs = match &cff {
        Some(cff) => u16::try_from(cff.glyph_count()).ok()?,
        None => sfnt.as_ref()?.glyph_count()?,
    };
    match &cff {
        Some(cff) => {
            if sfnt.is_none() {
                tables.insert(TAG_CFF, program.to_vec());
            }
            complete(&mut tables, cff, glyphs, reach);
        }
        None if tables.contains_key(&TAG_GLYF) => {
            let needed = [TAG_HEAD, HHEA, HMTX, LOCA, MAXP];
            if !needed.iter().all(|tag| tables.contains_key(tag)) {
                return None;
            }
        }
        None => {}
    }

    let mapped = |(c, glyph): (&char, &u16)| {
        let is_drawn = *glyph != 0 && *glyph < glyphs;
        is_drawn.then_some((u32::from(*c), *glyph))
    };
    let codes: BTreeMap<u32, u16> = characters.iter().filter_map(mapped).collect();
    if codes.is_empty() {
        return None;
    }
    tables.insert(CMAP, character_map(&codes)?);
    if let Some(adjustment) = tables.get_mut(&TAG_HEAD).and_then(|t| t.get_mut(8..12)) {
        // Of the file it was in: `assemble` writes this one's.
        adjustment.fill(0);
    }
    let tables: Vec<(u32, Vec<u8>)> = tables.into_iter().collect();
    Some(assemble(version, &tables))
}

/// The tables a font of `cff`'s outlines has beside them, those that are not there yet.
fn complete(
    tables: &mut BTreeMap<u32, Vec<u8>>,
    cff: &Cff<'_>,
    glyphs: u16,
    (above, below): (f64, f64),
) {
    // The outlines are drawn through their own matrix, which the units go by.
    let units = match tables.get(&TAG_HEAD).and_then(|head| head.get(18..20)) {
        Some(units) => f64::from(u16::from_be_bytes([units[0], units[1]])),
        None => {
            let units = (1.0 / cff.font_matrix_for(0)[0]).round();
            if UNITS.contains(&units) {
                units
            } else {
                1000.0
            }
        }
    };
    let bytes = |values: &[u16]| -> Vec<u8> {
        let values = values.iter().flat_map(|value| value.to_be_bytes());
        values.collect()
    };
    let signed = |value: f64| value.round().clamp(-32768.0, 32767.0) as i16 as u16;

    let (mut widest, mut hmtx) = (0, Vec::with_capacity(usize::from(glyphs) * 4));
    for glyph in 0..glyphs {
        let scale = cff.font_matrix_for(glyph)[0] * units;
        let advance = cff.advance(glyph).unwrap_or(0.0) * scale;
        let advance = advance.round().clamp(0.0, 65535.0) as u16;
        widest = widest.max(advance);
        hmtx.extend(bytes(&[advance, 0]));
    }
    // Both tables, or neither: the count that `hhea` ends with is of `hmtx`'s entries.
    if !(tables.contains_key(&HHEA) && tables.contains_key(&HMTX)) {
        let mut hhea = bytes(&[
            1,
            0,
            signed(above * units),
            signed(-below * units),
            0,
            widest,
        ]);
        // The bearings and the reach across, none stated; a caret that stands upright.
        hhea.extend(bytes(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, glyphs]));
        tables.insert(HHEA, hhea);
        tables.insert(HMTX, hmtx);
    }
    tables.entry(TAG_HEAD).or_insert_with(|| {
        let scale = cff.font_matrix_for(0)[0] * units;
        let [left, bottom, right, top] = cff.style().font_bbox.map(|at| signed(at * scale));
        // Version 1.0 of the table and of the font, the sum of the file to come, the
        // table's magic number, a baseline and a left edge at nought, and no date.
        let mut head = bytes(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0x0003, units as u16]);
        head.extend([0; 16]);
        // The box, no style, legible from eight pixels, and the format of `loca` and
        // `glyf`, which are not there.
        head.extend(bytes(&[left, bottom, right, top, 0, 8, 2, 0, 0]));
        head
    });
    // Version 0.5, of a font whose outlines are a CFF's.
    tables
        .entry(MAXP)
        .or_insert_with(|| bytes(&[0, 0x5000, glyphs]));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A CFF of `glyphs` beside `.notdef`, each a name and an advance, without outlines; its
    /// `FontMatrix` has an em of `units` where that is 2048, and is not there otherwise.
    fn cff(glyphs: &[(&str, u16)], units: Option<u16>) -> Vec<u8> {
        let index = |items: &[Vec<u8>]| -> Vec<u8> {
            let mut out = (items.len() as u16).to_be_bytes().to_vec();
            if items.is_empty() {
                return out;
            }
            out.push(2);
            let mut at = 1u16;
            out.extend(at.to_be_bytes());
            for item in items {
                at += item.len() as u16;
                out.extend(at.to_be_bytes());
            }
            out.extend(items.concat());
            out
        };
        // An operand of three bytes, and a charstring that is an advance and no outline.
        let number = |value: u16| [vec![28], value.to_be_bytes().to_vec()].concat();
        let drawn = |advance: u16| [number(advance), vec![14]].concat();
        let mut charstrings = vec![drawn(250)];
        charstrings.extend(glyphs.iter().map(|(_, advance)| drawn(*advance)));
        let charstrings = index(&charstrings);
        let names: Vec<Vec<u8>> = glyphs
            .iter()
            .map(|(name, _)| name.as_bytes().to_vec())
            .collect();
        let head = [vec![1, 0, 4, 1], index(&[b"T".to_vec()])].concat();
        let rest = [index(&names), index(&[])].concat();
        let mut charset = vec![0];
        charset.extend((0..names.len() as u16).flat_map(|name| (391 + name).to_be_bytes()));
        // A real number is its digits, four bits each, and so has a length of its own.
        let matrix: Vec<u8> = match units {
            // 1/2048 is 0.00048828125.
            Some(2048) => {
                let scale = [30, 0xA0, 0x00, 0x48, 0x82, 0x81, 0x25, 0xFF];
                let nought = [139];
                [
                    &scale[..],
                    &nought,
                    &nought,
                    &scale,
                    &nought,
                    &nought,
                    &[12, 7],
                ]
                .concat()
            }
            _ => Vec::new(),
        };
        let top = |charset: u16, charstrings: u16| {
            let offsets = [number(charset), vec![15], number(charstrings), vec![17]];
            index(&[[matrix.clone(), offsets.concat()].concat()])
        };
        let charset_at = head.len() + top(0, 0).len() + rest.len();
        let top = top(charset_at as u16, (charset_at + charset.len()) as u16);
        [head, top, rest, charset, charstrings].concat()
    }

    fn mapped(pairs: &[(char, u16)]) -> BTreeMap<char, u16> {
        pairs.iter().copied().collect()
    }

    /// A CFF by itself becomes a font that is read as one: its characters where they are
    /// said to be, the advances of its charstrings, its units, its glyphs and the reach
    /// of its letters.
    #[test]
    fn a_cff_becomes_a_font_of_its_outlines() {
        for (units, advance) in [(1000, 600), (2048, 1200)] {
            let program = cff(&[("a", advance), ("b", 300)], Some(units));
            let characters = mapped(&[
                ('a', 1),
                ('\u{0431}', 2),
                ('\u{1D51E}', 1),
                ('z', 9),
                ('y', 0),
            ]);
            let face = face_of(&program, &characters, (0.75, 0.25)).expect("a face");
            let face = Sfnt::parse(&face).expect("it is read");
            assert_eq!(face.version(), OTTO);
            assert_eq!(face.table(TAG_CFF), Some(&program[..]));
            assert_eq!(face.units_per_em, units);
            assert_eq!(face.glyph_count(), Some(3));
            assert_eq!(
                [1, 2].map(|glyph| face.advance(glyph)),
                [Some(advance), Some(300)]
            );
            let found = face.char_map();
            assert_eq!(found, [('a', 1), ('\u{0431}', 2), ('\u{1D51E}', 1)]);
            assert_eq!(face.glyph_for_char('\u{1D51E}'), Some(1));
            // The letters of the first plane are in the subtable every reader has.
            let plain = face.windows_char_map().expect("one of the first plane");
            assert_eq!(plain, [('a', 1), ('\u{0431}', 2)]);
            let reach = face
                .table(HHEA)
                .expect("one")
                .get(4..8)
                .expect("two fields");
            let reach = [[reach[0], reach[1]], [reach[2], reach[3]]].map(i16::from_be_bytes);
            assert_eq!(reach, [(units * 3 / 4) as i16, -((units / 4) as i16)]);
        }
        assert_eq!(
            face_of(&cff(&[("a", 1)], None), &mapped(&[('a', 0)]), (0.0, 0.0)),
            None
        );
        assert_eq!(face_of(b"%!PS", &mapped(&[('a', 1)]), (0.0, 0.0)), None);
    }

    /// An sfnt keeps its tables, but for its `cmap` and a signature of the file it was; what an
    /// `OpenType` program of a document leaves out is written.
    #[test]
    fn an_sfnt_keeps_its_tables_and_has_another_map() {
        let outlines = cff(&[("a", 600), ("b", 300)], None);
        let whole = face_of(&outlines, &mapped(&[('a', 1), ('b', 2)]), (0.75, 0.25));
        let whole = whole.expect("a face");
        let first = Sfnt::parse(&whole).expect("it is read");
        let other = face_of(&whole, &mapped(&[('q', 2)]), (0.5, 0.5)).expect("a face");
        let second = Sfnt::parse(&other).expect("it is read");
        assert_eq!(second.char_map(), [('q', 2)]);
        for tag in [HHEA, HMTX, MAXP, TAG_CFF] {
            assert_eq!(first.table(tag), second.table(tag));
        }

        let least = assemble(OTTO, &[(TAG_CFF, outlines.clone()), (DSIG, vec![0; 8])]);
        let made = face_of(&least, &mapped(&[('a', 1), ('b', 2)]), (0.75, 0.25));
        assert_eq!(made, Some(whole));

        // A `glyf` face says its own measures, or it is none.
        let glyf = [(TAG_GLYF, vec![0; 12]), (MAXP, vec![0, 1, 0, 0, 0, 2])];
        let glyf = assemble(0x0001_0000, &glyf);
        assert_eq!(face_of(&glyf, &mapped(&[('a', 1)]), (0.75, 0.25)), None);
    }
}
