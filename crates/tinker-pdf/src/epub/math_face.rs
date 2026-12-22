//! The faces a formula is set in: what layout measures its tokens by
//! ([`MathMetrics`]), and how the characters none of them has are drawn
//! (`docs/design/mathml.md`, *Faces*).
//!
//! A face with a `MATH` table answers from it and from its glyphs' own boxes.
//! One without answers with MathML Core's fallbacks (5.1) from its `OS/2` and
//! `post`, and a standard face from its published metrics.
//!
//! **A character no face covers** is most often a letter of the Mathematical
//! Alphanumeric Symbols, which `text-transform: math-auto` makes of every
//! variable, or a Greek letter or an operator, in a build that carries no
//! mathematics face. Each has its like among the standard 14: the italic letter
//! in the italic face, and the rest in Symbol. [`dress`] sets it so, and what
//! it does is what [`BookMetrics`] has measured, by the one function both ask
//! ([`stretches`]).
//!
//! **An operator that has grown** is glyphs of the face that draws its
//! character, named by that face's table, or characters where the face has no
//! word on growing; [`grown`] is what the page is drawn from.

use tinker_pdf_css::property::{FeatureSetting, FontFamily, FontStyle};
use tinker_pdf_font::base14::Standard14;
use tinker_pdf_font::cff::Cff;
use tinker_pdf_font::encoding::BuiltInEncoding;
use tinker_pdf_font::math_table::{GrowthAxis, MathConstant as C, MathTable};
use tinker_pdf_font::outline::{Outline, Segment};
use tinker_pdf_font::{glyf, Sfnt};
use tinker_pdf_layout::math::letters::{self, Variant};
use tinker_pdf_layout::math::operators;
use tinker_pdf_layout::metrics::{
    Assembly, AssemblyPart, Construction, FaceMeasures, FontRequest, Growth, MathConstants,
    MathGlyph, MathInk, MathMetrics, PlacedGlyph, Shaper, ShapingContext, StretchAxis,
};
use tinker_pdf_layout::{MathRun, TextRun};
use tinker_pdf_shape::unicode;

use super::paint::{
    choose, request, shape_with, stand_in, BookMetrics, Chosen, Face, FamilyPlan, Generic,
};
use super::read::PX_TO_PT;
use super::typeface::{EmbeddedFace, FaceSet};
use crate::shaping::Placed;

/// The family of a run drawn in Symbol ([`dress`]): a name no stylesheet can
/// write, since CSS reads U+0000 as U+FFFD (`css-syntax-3` 3.3).
const SYMBOL_FAMILY: &str = "\u{0}Symbol";

/// Symbol's radical sign, and where its ink ends, in thousandths of an em: 34
/// short of its advance (`Symbol.afm`), and where the bar the face has for it,
/// `radicalex`, takes over. So wide is the sign for the bar MathML draws,
/// which begins where the sign's box ends.
const SYMBOL_RADICAL: (&str, f64) = ("\u{221A}", 515.0);

/// Whether a run is one [`dress`] set in Symbol.
pub(super) fn is_symbol(run: &TextRun) -> bool {
    run.math.is_some()
        && matches!(run.families.as_slice(), [FontFamily::Named(name)] if name == SYMBOL_FAMILY)
}

/// What a stretch of a formula's text is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dress {
    /// The face its style asks for, or the one a character it asks for falls
    /// back to.
    Asked(Chosen),
    /// A standard face with a style of its own, for letters that are that
    /// style of a plain one.
    Like(Face),
    /// Symbol.
    Symbol,
}

/// A stretch of a formula's text drawn in one face, as the characters that
/// draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stretch {
    text: String,
    dress: Dress,
}

/// `text` as the stretches it is drawn in.
fn stretches(faces: &FaceSet, font: &FontRequest<'_>, text: &str) -> Vec<Stretch> {
    let plan = FamilyPlan::new(faces, font);
    let mut out: Vec<Stretch> = Vec::with_capacity(1);
    for (_, c, chosen) in plan.each_in(text) {
        let (dress, c) = dressed(chosen, c);
        match out.last_mut() {
            Some(last) if last.dress == dress => last.text.push(c),
            _ => out.push(Stretch {
                text: c.to_string(),
                dress,
            }),
        }
    }
    out
}

/// How `c` is drawn, where `chosen` is the face text would be drawn in.
fn dressed(chosen: Chosen, c: char) -> (Dress, char) {
    let Chosen::Standard(face) = chosen else {
        return (Dress::Asked(chosen), c);
    };
    if face.covers(c) {
        return (Dress::Asked(chosen), c);
    }
    let symbol = BuiltInEncoding::Symbol;
    if let Some((plain, variant)) = letters::plain(c) {
        if let Some(like) = like(face, variant) {
            if like.covers(plain) {
                return (Dress::Like(like), plain);
            }
            // A Greek letter, which Symbol has upright.
            if symbol.name_for(plain).is_some() {
                return (Dress::Symbol, plain);
            }
        }
    }
    if symbol.name_for(c).is_some() {
        return (Dress::Symbol, c);
    }
    (Dress::Asked(chosen), c)
}

/// The standard face whose plain letters are this style's. The script, the
/// blackletter and the double-struck letters have none.
fn like(face: Face, variant: Variant) -> Option<Face> {
    let (generic, bold, italic) = match variant {
        Variant::Bold => (face.generic, true, false),
        Variant::Italic => (face.generic, false, true),
        Variant::BoldItalic => (face.generic, true, true),
        Variant::SansSerif => (Generic::SansSerif, false, false),
        Variant::BoldSansSerif => (Generic::SansSerif, true, false),
        Variant::SansSerifItalic => (Generic::SansSerif, false, true),
        Variant::SansSerifBoldItalic => (Generic::SansSerif, true, true),
        Variant::Monospace => (Generic::Monospace, false, false),
        _ => return None,
    };
    Some(Face {
        generic,
        bold,
        italic,
    })
}

/// Gives each run of a formula's text the face that draws it, on every page of
/// a chapter: a run with characters no face of its style covers is cut into the
/// stretches they are drawn in, each as wide as it was measured. Before
/// anything else reads a page's runs.
pub(crate) fn dress(runs: &mut Vec<TextRun>, faces: &FaceSet) {
    if !runs.iter().any(|run| run.math.is_some()) {
        return;
    }
    let metrics = BookMetrics::with(faces);
    let taken = std::mem::take(runs);
    runs.reserve(taken.len());
    for run in taken {
        if run.math != Some(MathRun::Text) {
            runs.push(run);
            continue;
        }
        let stretches = stretches(faces, &request(&run), &run.text);
        if stretches
            .iter()
            .all(|stretch| matches!(stretch.dress, Dress::Asked(_)))
        {
            runs.push(run);
            continue;
        }
        let mut x = run.x;
        for stretch in stretches {
            let mut piece = run.clone();
            match stretch.dress {
                Dress::Asked(_) => {}
                Dress::Like(face) => {
                    let family = match face.generic {
                        Generic::Serif => FontFamily::Serif,
                        Generic::SansSerif => FontFamily::SansSerif,
                        Generic::Monospace => FontFamily::Monospace,
                    };
                    piece.families = vec![family];
                    (piece.weight, piece.style) = asked_of(face);
                }
                Dress::Symbol => {
                    piece.families = vec![FontFamily::Named(SYMBOL_FAMILY.to_owned())];
                }
            }
            piece.width =
                metrics.advance_of(&stretch, &request(&run)) + spacing(&run, &stretch.text);
            piece.text = stretch.text;
            piece.x = x;
            x += piece.width;
            runs.push(piece);
        }
    }
}

/// What draws an operator its own glyph does not ([`MathRun::Grown`]).
pub(super) enum Grown {
    /// Glyphs of an embedded face, by its index, each placed from the run's
    /// origin, in points, and with what it reads as.
    Glyphs(usize, Vec<Placed>),
    /// Characters, each a run of its own in the face that has it.
    Characters(Vec<TextRun>),
}

/// How `run` is drawn, where it is an operator its own glyph does not draw: in
/// the face its measures were taken of.
///
/// A glyph alone reads as the operator. The parts of an assembly are drawn
/// inside a span that says it, and each reads as the piece of it Unicode names,
/// where it is that piece's glyph, for a reader that asks the glyphs.
pub(super) fn grown(run: &TextRun, faces: &FaceSet) -> Option<Grown> {
    let Some(MathRun::Grown { parts, .. }) = &run.math else {
        return None;
    };
    let font = request(run);
    let metrics = BookMetrics::with(faces);
    let mut glyphs: Vec<Placed> = Vec::new();
    let mut drawn_for = None;
    let mut characters: Vec<TextRun> = Vec::new();
    for part in parts {
        match part.glyph {
            MathGlyph::Glyph { of, id } => {
                drawn_for = Some(of);
                glyphs.push(Placed {
                    id,
                    text: run.text.clone(),
                    x: part.x * PX_TO_PT,
                    rise: -part.y * PX_TO_PT,
                    inserted: false,
                    cluster: 0,
                });
            }
            MathGlyph::Char(c) => {
                let text = c.to_string();
                characters.push(TextRun {
                    x: run.x + part.x,
                    y: run.y + part.y,
                    width: metrics.width(&text, &font),
                    text,
                    math: Some(MathRun::Text),
                    ..run.clone()
                });
            }
        }
    }
    let face = drawn_for.map(|of| (of, choose(faces, &font, Some(of))));
    let Some((of, Chosen::Embedded(index))) = face else {
        dress(&mut characters, faces);
        return Some(Grown::Characters(characters));
    };
    let sfnt = faces
        .face(index)
        .and_then(|face| Sfnt::parse(&face.program));
    if let (Some(sfnt), Some(pieces), 2..) = (sfnt, operators::pieces(of), glyphs.len()) {
        let named = [
            Some(pieces.start),
            Some(pieces.extender),
            pieces.middle,
            pieces.end,
        ]
        .map(|piece| piece.and_then(|c| Some((sfnt.glyph_for_char(c)?, c))));
        for glyph in &mut glyphs {
            let piece = named.iter().flatten().find(|(id, _)| *id == glyph.id);
            if let Some((_, c)) = piece {
                glyph.text = c.to_string();
            }
        }
    }
    Some(Grown::Glyphs(index, glyphs))
}

/// The spacing a run's style adds to `text`, as layout measured it.
fn spacing(run: &TextRun, text: &str) -> f64 {
    let letters = text
        .chars()
        .filter(|c| super::paint::letter_spaced(*c))
        .count();
    let spaces = text.chars().filter(|c| *c == ' ').count();
    run.letter_spacing * letters as f64 + run.word_spacing * spaces as f64
}

/// The weight and slope that ask for a standard face.
fn asked_of(face: Face) -> (u16, FontStyle) {
    (
        if face.bold { 700 } else { 400 },
        if face.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    )
}

impl BookMetrics<'_> {
    /// How wide a stretch is drawn, in the units of `font`'s size.
    fn advance_of(&self, stretch: &Stretch, font: &FontRequest<'_>) -> f64 {
        let of_face = |face: Standard14| {
            stretch
                .text
                .chars()
                .map(|c| face.glyph(c).map(|glyph| f64::from(glyph.advance)))
                .sum::<Option<f64>>()
                .map(|sum| sum * font.size / 1000.0)
        };
        match stretch.dress {
            Dress::Symbol if stretch.text == SYMBOL_RADICAL.0 => {
                SYMBOL_RADICAL.1 * font.size / 1000.0
            }
            Dress::Symbol => of_face(Standard14::Symbol).unwrap_or(0.0),
            Dress::Like(face) | Dress::Asked(Chosen::Standard(face)) => {
                // The published advance of every glyph the face has, and
                // otherwise as text is measured.
                of_face(face.standard()).unwrap_or_else(|| {
                    stretch
                        .text
                        .chars()
                        .map(|c| self.advance_in_face(Chosen::Standard(face), c, font))
                        .sum()
                })
            }
            Dress::Asked(Chosen::Embedded(_)) => {
                self.shape_in(&stretch.text, font, false, &ShapingContext::NONE)
                    .advance
            }
        }
    }

    /// The first available face of `font` (`css-fonts-4` 2.1), where it is one
    /// this process has a program for.
    fn first_face(&self, font: &FontRequest<'_>) -> Result<&EmbeddedFace, Face> {
        match choose(self.faces(), font, None) {
            Chosen::Embedded(index) => self.faces().face(index).ok_or(Face {
                generic: Generic::Serif,
                bold: false,
                italic: false,
            }),
            Chosen::Standard(face) => Err(face),
        }
    }

    /// The embedded face that draws `ch`, where one does.
    fn face_of(&self, ch: char, font: &FontRequest<'_>) -> Option<&EmbeddedFace> {
        match choose(self.faces(), font, Some(ch)) {
            Chosen::Embedded(index) => self.faces().face(index),
            Chosen::Standard(_) => None,
        }
    }
}

impl MathMetrics for BookMetrics<'_> {
    fn constants(&self, font: &FontRequest<'_>) -> MathConstants {
        let face = match self.first_face(font) {
            Ok(face) => face,
            Err(face) => return MathConstants::fallback(&standard_measures(face, font.size)),
        };
        let Some(sfnt) = Sfnt::parse(&face.program) else {
            return MathConstants::fallback(&FaceMeasures {
                em: font.size,
                x_height: font.size * 0.5,
                rule: 0.0,
                subscript_offset: 0.0,
                superscript_offset: 0.0,
            });
        };
        let scale = font.size / f64::from(sfnt.units_per_em.max(1));
        let own = MathConstants::fallback(&measures(&sfnt, font.size, scale));
        match MathTable::of(&sfnt) {
            Some(table) => constants_of(&table, &own, scale),
            None => own,
        }
    }

    fn ink(&self, text: &str, font: &FontRequest<'_>) -> MathInk {
        let mut out: Option<MathInk> = None;
        let mut add = |ascent: f64, descent: f64| {
            let ink = out.get_or_insert(MathInk {
                ascent,
                descent,
                ..MathInk::default()
            });
            ink.ascent = ink.ascent.max(ascent);
            ink.descent = ink.descent.max(descent);
        };
        // The one glyph the text is, if it is one, and its face.
        let mut only: Option<(usize, u16)> = None;
        let mut glyphs = 0usize;
        for stretch in stretches(self.faces(), font, text) {
            match stretch.dress {
                Dress::Asked(Chosen::Embedded(index)) => {
                    let Some(face) = self.faces().face(index) else {
                        continue;
                    };
                    let (Some(sfnt), Some(shaped)) = (
                        Sfnt::parse(&face.program),
                        shape_with(face, &stretch.text, font, false),
                    ) else {
                        continue;
                    };
                    let scale = font.size / f64::from(sfnt.units_per_em.max(1));
                    let boxes = Boxes::of(&sfnt);
                    for PlacedGlyph {
                        glyph, y_offset, ..
                    } in shaped.glyphs
                    {
                        glyphs += 1;
                        only = Some((index, glyph));
                        if let Some((low, high)) = boxes.vertical(glyph) {
                            add(high * scale + y_offset, -(low * scale + y_offset));
                        }
                    }
                }
                Dress::Like(face) | Dress::Asked(Chosen::Standard(face)) => {
                    glyphs += 2;
                    for c in stretch.text.chars() {
                        if let Some((ascent, descent)) = standard_ink(face, c) {
                            add(ascent * font.size, descent * font.size);
                        }
                    }
                }
                Dress::Symbol => {
                    glyphs += 2;
                    for c in stretch.text.chars() {
                        if let Some(glyph) = Standard14::Symbol.glyph(c) {
                            add(
                                f64::from(glyph.ascent) * font.size / 1000.0,
                                f64::from(glyph.descent) * font.size / 1000.0,
                            );
                        }
                    }
                }
            }
        }
        let mut ink = out.unwrap_or_default();
        if let (Some((index, glyph)), 1) = (only, glyphs) {
            if let Some(sfnt) = self
                .faces()
                .face(index)
                .and_then(|face| Sfnt::parse(&face.program))
            {
                let scale = font.size / f64::from(sfnt.units_per_em.max(1));
                if let Some(table) = MathTable::of(&sfnt) {
                    ink.italic = table
                        .italics_correction(glyph)
                        .map_or(0.0, |units| f64::from(units) * scale);
                    ink.accent = table
                        .top_accent_attachment(glyph)
                        .map(|units| f64::from(units) * scale);
                }
            }
        }
        ink
    }

    fn width(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        stretches(self.faces(), font, text)
            .iter()
            .map(|stretch| self.advance_of(stretch, font))
            .sum()
    }

    fn glyph(&self, glyph: MathGlyph, font: &FontRequest<'_>) -> (f64, MathInk) {
        let (of, id) = match glyph {
            MathGlyph::Char(c) => {
                let mut text = [0; 4];
                let text = c.encode_utf8(&mut text);
                return (self.width(text, font), self.ink(text, font));
            }
            MathGlyph::Glyph { of, id } => (of, id),
        };
        let face = self.face_of(of, font);
        let Some(sfnt) = face.and_then(|face| Sfnt::parse(&face.program)) else {
            return (0.0, MathInk::default());
        };
        let scale = font.size / f64::from(sfnt.units_per_em.max(1));
        let (low, high) = Boxes::of(&sfnt).vertical(id).unwrap_or_default();
        let table = MathTable::of(&sfnt);
        let units = |value: Option<i16>| value.map(|units| f64::from(units) * scale);
        let ink = MathInk {
            ascent: high * scale,
            descent: -low * scale,
            italic: units(table.and_then(|table| table.italics_correction(id))).unwrap_or(0.0),
            accent: units(table.and_then(|table| table.top_accent_attachment(id))),
        };
        (f64::from(sfnt.advance(id).unwrap_or(0)) * scale, ink)
    }

    fn growth(&self, glyph: MathGlyph, axis: StretchAxis, font: &FontRequest<'_>) -> Growth {
        let (MathGlyph::Char(of) | MathGlyph::Glyph { of, .. }) = glyph;
        let face = self.face_of(of, font);
        let Some(sfnt) = face.and_then(|face| Sfnt::parse(&face.program)) else {
            return Growth::Unstated;
        };
        let Some((table, least)) =
            MathTable::of(&sfnt).and_then(|table| Some((table, table.min_connector_overlap()?)))
        else {
            return Growth::Unstated;
        };
        let own = match glyph {
            MathGlyph::Char(c) => sfnt.glyph_for_char(c),
            MathGlyph::Glyph { id, .. } => Some(id),
        };
        let axis = match axis {
            StretchAxis::Inline => GrowthAxis::Horizontal,
            StretchAxis::Block => GrowthAxis::Vertical,
        };
        let Some(construction) = own.and_then(|own| table.construction(own, axis)) else {
            return Growth::Fixed;
        };
        let scale = font.size / f64::from(sfnt.units_per_em.max(1));
        let units = |units: u16| f64::from(units) * scale;
        let size = |id: u16| {
            if Some(id) == own {
                glyph
            } else {
                MathGlyph::Glyph { of, id }
            }
        };
        Growth::Stated(Construction {
            sizes: construction
                .variants()
                .map(|variant| (size(variant.glyph), units(variant.advance)))
                .collect(),
            assembly: construction.assembly().map(|assembly| Assembly {
                parts: assembly
                    .parts()
                    .map(|part| AssemblyPart {
                        glyph: MathGlyph::Glyph { of, id: part.glyph },
                        measure: units(part.full_advance),
                        start: units(part.start_connector),
                        end: units(part.end_connector),
                        extender: part.extender,
                    })
                    .collect(),
                min_overlap: units(least),
                italic: f64::from(assembly.italics_correction()) * scale,
            }),
        })
    }

    fn covers(&self, ch: char, font: &FontRequest<'_>) -> bool {
        stretches(self.faces(), font, ch.encode_utf8(&mut [0; 4]))
            .iter()
            .all(|stretch| match stretch.dress {
                Dress::Like(_) | Dress::Symbol => true,
                Dress::Asked(Chosen::Standard(face)) => face.covers(ch),
                Dress::Asked(Chosen::Embedded(index)) => self
                    .faces()
                    .face(index)
                    .and_then(|face| Sfnt::parse(&face.program))
                    .and_then(|sfnt| sfnt.glyph_for_char(ch))
                    .is_some_and(|glyph| glyph != 0),
            })
    }

    fn mirrored(&self, ch: char, font: &FontRequest<'_>) -> MathGlyph {
        if let Some(image) = unicode::mirrored(ch) {
            return MathGlyph::Char(image);
        }
        // `rtlm` is for the characters that leaves: a radical, a summation, an
        // integral.
        let own = MathGlyph::Char(ch);
        let Some(face) = self.face_of(ch, font) else {
            return own;
        };
        let asked = FontRequest {
            features: &[FeatureSetting {
                tag: *b"rtlm",
                value: 1,
            }],
            ..*font
        };
        let known = Sfnt::parse(&face.program).and_then(|sfnt| sfnt.glyph_for_char(ch));
        match shape_with(face, ch.encode_utf8(&mut [0; 4]), &asked, false) {
            Some(shaped) => match shaped.glyphs.as_slice() {
                [only] if known.is_some_and(|known| known != only.glyph) => MathGlyph::Glyph {
                    of: ch,
                    id: only.glyph,
                },
                _ => own,
            },
            None => own,
        }
    }
}

/// The vertical extents of a face's glyphs, in its units.
enum Boxes<'s, 'a> {
    /// `glyf` headers, which state them.
    TrueType(&'s Sfnt<'a>),
    /// `CFF` outlines, which state none, and the face's units to an em.
    Cff(Box<Cff<'a>>, f64),
    None,
}

impl<'s, 'a> Boxes<'s, 'a> {
    fn of(sfnt: &'s Sfnt<'a>) -> Boxes<'s, 'a> {
        if sfnt.table(u32::from_be_bytes(*b"glyf")).is_some() {
            return Boxes::TrueType(sfnt);
        }
        match sfnt
            .table(u32::from_be_bytes(*b"CFF "))
            .and_then(Cff::parse)
        {
            Some(cff) => Boxes::Cff(Box::new(cff), f64::from(sfnt.units_per_em.max(1))),
            None => Boxes::None,
        }
    }

    /// How low and how high a glyph's ink reaches; `None` for one with none.
    fn vertical(&self, glyph: u16) -> Option<(f64, f64)> {
        match self {
            Boxes::TrueType(sfnt) => {
                let bounds = glyf::bounds(sfnt, glyph)?;
                (bounds != glyf::Bounds::default())
                    .then(|| (f64::from(bounds.y_min), f64::from(bounds.y_max)))
            }
            Boxes::Cff(cff, units) => {
                let (low, high) = extent(&cff.outline(glyph)?)?;
                let scale = cff.font_matrix_for(glyph)[3] * units;
                Some((low * scale, high * scale))
            }
            Boxes::None => None,
        }
    }
}

/// How low and how high an outline is drawn: its points, and the turns its
/// curves take between them, which a control point only bounds. `None` for one
/// that draws nothing.
fn extent(outline: &Outline) -> Option<(f64, f64)> {
    let mut found: Option<(f64, f64)> = None;
    let mut add = |y: f64| {
        if y.is_finite() {
            let (low, high) = found.unwrap_or((y, y));
            found = Some((low.min(y), high.max(y)));
        }
    };
    let mut from = 0.0;
    // Where a contour starts is on it once something is drawn from there.
    let mut started = false;
    for segment in &outline.segments {
        let (controls, to) = match *segment {
            Segment::MoveTo { y, .. } => {
                (from, started) = (y, false);
                continue;
            }
            Segment::Close => continue,
            Segment::LineTo { y, .. } => (None, y),
            // The cubic of the same curve.
            Segment::QuadTo { cy, y, .. } => {
                let third = |end: f64| end + (cy - end) * 2.0 / 3.0;
                (Some((third(from), third(y))), y)
            }
            Segment::CurveTo { c1y, c2y, y, .. } => (Some((c1y, c2y)), y),
        };
        if !started {
            add(from);
            started = true;
        }
        if let Some((c1, c2)) = controls {
            let (d0, d1, d2) = (c1 - from, c2 - c1, to - c2);
            let (a, b, c) = (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0);
            let root = (b * b - 4.0 * a * c).sqrt();
            let turns = if a == 0.0 {
                [-c / b, f64::NAN]
            } else {
                [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a)]
            };
            for t in turns.into_iter().filter(|t| *t > 0.0 && *t < 1.0) {
                let between = |p: f64, q: f64| p + (q - p) * t;
                let (p, q, r) = (between(from, c1), between(c1, c2), between(c2, to));
                add(between(between(p, q), between(q, r)));
            }
        }
        add(to);
        from = to;
    }
    found
}

/// What a face without a `MATH` table says of itself (5.1): `OS/2`'s
/// `sxHeight` and its script offsets and `post`'s `underlineThickness`, each
/// nought where the table is not there, but for the x-height, which CSS takes
/// as half an em (`css-values-4` 6.1.1).
fn measures(sfnt: &Sfnt<'_>, size: f64, scale: f64) -> FaceMeasures {
    let field = |table: &[u8; 4], at: usize| -> Option<f64> {
        let table = sfnt.table(u32::from_be_bytes(*table))?;
        let bytes = [*table.get(at)?, *table.get(at + 1)?];
        Some(f64::from(i16::from_be_bytes(bytes)) * scale)
    };
    // `sxHeight` came with version 2 of the table.
    let has_x_height = field(b"OS/2", 0).is_some_and(|version| version >= 2.0 * scale);
    FaceMeasures {
        em: size,
        x_height: field(b"OS/2", 86)
            .filter(|height| has_x_height && *height > 0.0)
            .unwrap_or(size * 0.5),
        rule: field(b"post", 10).unwrap_or(0.0),
        subscript_offset: field(b"OS/2", 16).unwrap_or(0.0),
        superscript_offset: field(b"OS/2", 24).unwrap_or(0.0),
    }
}

/// What a standard face says of itself: its `x`, the underline thickness every
/// one of the metrics files states, and the script offsets of the face drawn in
/// its place, which the files have no field for.
fn standard_measures(face: Face, size: f64) -> FaceMeasures {
    let x = face
        .standard()
        .glyph('x')
        .map_or(500.0, |glyph| f64::from(glyph.ascent));
    let (subscript, superscript) = match face.generic {
        Generic::Serif => (293.0, 928.0),
        Generic::SansSerif => (283.0, 977.0),
        Generic::Monospace => (285.0, 865.0),
    };
    FaceMeasures {
        em: size,
        x_height: x * size / 1000.0,
        rule: size * 0.05,
        subscript_offset: subscript * size / 2048.0,
        superscript_offset: superscript * size / 2048.0,
    }
}

/// How far `c`'s ink reaches above and below the baseline in a standard face,
/// in ems: by the metrics the face publishes, and in its stand-in where that
/// draws it.
fn standard_ink(face: Face, c: char) -> Option<(f64, f64)> {
    if let Some(glyph) = face.standard().glyph(c) {
        return Some((
            f64::from(glyph.ascent) / 1000.0,
            f64::from(glyph.descent) / 1000.0,
        ));
    }
    let sfnt = stand_in(face)?;
    let glyph = sfnt.glyph_for_char(c).filter(|glyph| *glyph != 0)?;
    let (low, high) = Boxes::of(sfnt).vertical(glyph)?;
    let units = f64::from(sfnt.units_per_em.max(1));
    Some((high / units, -low / units))
}

/// Every constant the face's table states, scaled, and `own` for one it does
/// not.
fn constants_of(table: &MathTable<'_>, own: &MathConstants, scale: f64) -> MathConstants {
    let length = |constant: C, own: f64| {
        table
            .constant(constant)
            .map_or(own, |units| f64::from(units) * scale)
    };
    MathConstants {
        display_operator_min_height: length(
            C::DisplayOperatorMinHeight,
            own.display_operator_min_height,
        ),
        axis_height: length(C::AxisHeight, own.axis_height),
        accent_base_height: length(C::AccentBaseHeight, own.accent_base_height),
        subscript_shift_down: length(C::SubscriptShiftDown, own.subscript_shift_down),
        subscript_top_max: length(C::SubscriptTopMax, own.subscript_top_max),
        subscript_baseline_drop_min: length(
            C::SubscriptBaselineDropMin,
            own.subscript_baseline_drop_min,
        ),
        superscript_shift_up: length(C::SuperscriptShiftUp, own.superscript_shift_up),
        superscript_shift_up_cramped: length(
            C::SuperscriptShiftUpCramped,
            own.superscript_shift_up_cramped,
        ),
        superscript_bottom_min: length(C::SuperscriptBottomMin, own.superscript_bottom_min),
        superscript_baseline_drop_max: length(
            C::SuperscriptBaselineDropMax,
            own.superscript_baseline_drop_max,
        ),
        sub_superscript_gap_min: length(C::SubSuperscriptGapMin, own.sub_superscript_gap_min),
        superscript_bottom_max_with_subscript: length(
            C::SuperscriptBottomMaxWithSubscript,
            own.superscript_bottom_max_with_subscript,
        ),
        space_after_script: length(C::SpaceAfterScript, own.space_after_script),
        upper_limit_gap_min: length(C::UpperLimitGapMin, own.upper_limit_gap_min),
        upper_limit_baseline_rise_min: length(
            C::UpperLimitBaselineRiseMin,
            own.upper_limit_baseline_rise_min,
        ),
        lower_limit_gap_min: length(C::LowerLimitGapMin, own.lower_limit_gap_min),
        lower_limit_baseline_drop_min: length(
            C::LowerLimitBaselineDropMin,
            own.lower_limit_baseline_drop_min,
        ),
        stack_top_shift_up: length(C::StackTopShiftUp, own.stack_top_shift_up),
        stack_top_display_style_shift_up: length(
            C::StackTopDisplayStyleShiftUp,
            own.stack_top_display_style_shift_up,
        ),
        stack_bottom_shift_down: length(C::StackBottomShiftDown, own.stack_bottom_shift_down),
        stack_bottom_display_style_shift_down: length(
            C::StackBottomDisplayStyleShiftDown,
            own.stack_bottom_display_style_shift_down,
        ),
        stack_gap_min: length(C::StackGapMin, own.stack_gap_min),
        stack_display_style_gap_min: length(
            C::StackDisplayStyleGapMin,
            own.stack_display_style_gap_min,
        ),
        stretch_stack_top_shift_up: length(
            C::StretchStackTopShiftUp,
            own.stretch_stack_top_shift_up,
        ),
        stretch_stack_bottom_shift_down: length(
            C::StretchStackBottomShiftDown,
            own.stretch_stack_bottom_shift_down,
        ),
        stretch_stack_gap_above_min: length(
            C::StretchStackGapAboveMin,
            own.stretch_stack_gap_above_min,
        ),
        stretch_stack_gap_below_min: length(
            C::StretchStackGapBelowMin,
            own.stretch_stack_gap_below_min,
        ),
        fraction_numerator_shift_up: length(
            C::FractionNumeratorShiftUp,
            own.fraction_numerator_shift_up,
        ),
        fraction_numerator_display_style_shift_up: length(
            C::FractionNumeratorDisplayStyleShiftUp,
            own.fraction_numerator_display_style_shift_up,
        ),
        fraction_denominator_shift_down: length(
            C::FractionDenominatorShiftDown,
            own.fraction_denominator_shift_down,
        ),
        fraction_denominator_display_style_shift_down: length(
            C::FractionDenominatorDisplayStyleShiftDown,
            own.fraction_denominator_display_style_shift_down,
        ),
        fraction_numerator_gap_min: length(
            C::FractionNumeratorGapMin,
            own.fraction_numerator_gap_min,
        ),
        fraction_num_display_style_gap_min: length(
            C::FractionNumDisplayStyleGapMin,
            own.fraction_num_display_style_gap_min,
        ),
        fraction_rule_thickness: length(C::FractionRuleThickness, own.fraction_rule_thickness),
        fraction_denominator_gap_min: length(
            C::FractionDenominatorGapMin,
            own.fraction_denominator_gap_min,
        ),
        fraction_denom_display_style_gap_min: length(
            C::FractionDenomDisplayStyleGapMin,
            own.fraction_denom_display_style_gap_min,
        ),
        overbar_vertical_gap: length(C::OverbarVerticalGap, own.overbar_vertical_gap),
        overbar_extra_ascender: length(C::OverbarExtraAscender, own.overbar_extra_ascender),
        underbar_vertical_gap: length(C::UnderbarVerticalGap, own.underbar_vertical_gap),
        underbar_extra_descender: length(C::UnderbarExtraDescender, own.underbar_extra_descender),
        radical_vertical_gap: length(C::RadicalVerticalGap, own.radical_vertical_gap),
        radical_display_style_vertical_gap: length(
            C::RadicalDisplayStyleVerticalGap,
            own.radical_display_style_vertical_gap,
        ),
        radical_rule_thickness: length(C::RadicalRuleThickness, own.radical_rule_thickness),
        radical_extra_ascender: length(C::RadicalExtraAscender, own.radical_extra_ascender),
        radical_kern_before_degree: length(
            C::RadicalKernBeforeDegree,
            own.radical_kern_before_degree,
        ),
        radical_kern_after_degree: length(C::RadicalKernAfterDegree, own.radical_kern_after_degree),
        radical_degree_bottom_raise_percent: table
            .constant(C::RadicalDegreeBottomRaisePercent)
            .map_or(own.radical_degree_bottom_raise_percent, |percent| {
                f64::from(percent) / 100.0
            }),
    }
}

/// What a formula is laid out by where no face at hand has a `MATH` table: the
/// standard faces' published metrics. A build that carries a mathematics face
/// has one.
#[cfg(all(test, not(feature = "fallback-math")))]
mod published {
    use tinker_pdf_css::cascade::ComputedStyle;
    use tinker_pdf_css::property::{Display, FontKerning, FontOpticalSizing};
    use tinker_pdf_layout::math::{MathElement, MathNode};
    use tinker_pdf_layout::{layout, BoxNode, Limits, Options};

    use super::*;

    /// The body face at `size`, upright.
    fn font(size: f64) -> FontRequest<'static> {
        FontRequest {
            families: &[FontFamily::Serif],
            weight: 400,
            style: FontStyle::Normal,
            size,
            kerning: FontKerning::Auto,
            features: &[],
            variations: &[],
            optical_sizing: FontOpticalSizing::Auto,
            language: None,
        }
    }

    /// The published boxes and advances, `Times-Italic.afm`'s and
    /// `Symbol.afm`'s: 𝑥 is Times-Italic's `x`, 444 wide with a box from −11
    /// to 441, ∈ is Symbol's `element`, 713 wide from 0 to 468, and √ its
    /// `radical`, whose box ends at 515 and reaches from −38 to 917, unless the
    /// serif's stand-in is there, which has one.
    #[test]
    fn a_character_no_face_covers_is_measured_as_its_like() {
        let faces = FaceSet::new();
        let metrics = BookMetrics::with(&faces);
        let math: &dyn MathMetrics = &metrics;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let mut published = vec![
            ("f", 333.0, 683.0, 0.0),
            ("\u{1D465}", 444.0, 441.0, 11.0),
            ("\u{2208}", 713.0, 468.0, 0.0),
            ("\u{1D465}\u{2208}1", 1657.0, 676.0, 11.0),
        ];
        if cfg!(not(feature = "bundled-fonts")) {
            published.push(("\u{221A}", 515.0, 917.0, 38.0));
        }
        for (text, advance, ascent, descent) in published {
            assert!(near(math.width(text, &font(1000.0)), advance), "{text}");
            let ink = math.ink(text, &font(1000.0));
            assert!(near(ink.ascent, ascent), "{text}: {ink:?}");
            assert!(near(ink.descent, descent), "{text}: {ink:?}");
            assert!(near(math.width(text, &font(10.0)), advance / 100.0));
        }
        // A blank has no ink, and stands on the baseline.
        assert_eq!(math.ink(" ", &font(10.0)), MathInk::default());
    }

    /// A formula's run is cut where the face that draws it changes, and what
    /// is drawn takes the room that was measured.
    #[test]
    fn a_run_is_dressed_in_the_faces_it_was_measured_in() {
        let mut style = ComputedStyle::initial();
        style.display = Display::Math;
        style.font_size = 100.0;
        let token = MathElement::Token {
            text: "a\u{1D465}\u{2208}\u{1D6FC}1".to_owned(),
            space_like: false,
        };
        let tree = BoxNode::math(MathNode::new(token, style, Vec::new()));
        let faces = FaceSet::new();
        let metrics = BookMetrics::with(&faces);
        let mut laid = layout(
            &tree,
            &metrics,
            &Options::new(1000.0, 1000.0),
            &Limits::DEFAULT,
        )
        .expect("a layout");
        let runs = &mut laid.pages[0].runs;
        let [whole] = runs.as_slice() else {
            panic!("one run, {runs:?}");
        };
        let whole = whole.clone();
        dress(runs, &faces);
        let said: Vec<(&str, FontStyle, bool)> = runs
            .iter()
            .map(|run| (run.text.as_str(), run.style, is_symbol(run)))
            .collect();
        let greek = if cfg!(feature = "bundled-fonts") {
            // The italic face's stand-in has the letter.
            ("\u{3B1}", FontStyle::Italic, false)
        } else {
            ("\u{3B1}", FontStyle::Normal, true)
        };
        let mut expected = vec![
            ("a", FontStyle::Normal, false),
            ("x", FontStyle::Italic, false),
            ("\u{2208}", FontStyle::Normal, true),
            greek,
            ("1", FontStyle::Normal, false),
        ];
        if greek.2 {
            // One stretch of Symbol.
            expected.splice(2..4, [("\u{2208}\u{3B1}", FontStyle::Normal, true)]);
        }
        assert_eq!(said, expected);
        let mut x = whole.x;
        for run in runs.iter() {
            assert!((run.x - x).abs() < 1e-9, "{run:?}");
            assert_eq!(run.y, whole.y);
            x += run.width;
        }
        assert!((x - whole.x - whole.width).abs() < 1e-9);
    }

    /// A tall fence in a face with no word on growing: its pieces in Symbol, by
    /// `Symbol.afm`'s boxes (`parenleftbt` −293 to 926, `parenleftex` −85 to
    /// 925, `parenlefttp` −293 to 926), each standing on the last and all of
    /// them as tall as what they stand beside, about its axis.
    #[test]
    fn a_tall_fence_is_built_from_symbols_pieces() {
        let styled = |display: Display| {
            let mut style = ComputedStyle::initial();
            style.display = display;
            style.font_size = 100.0;
            style
        };
        let element = |name: &str, text: &str, stated: &'static [(&str, &str)]| {
            let of = |name: &str| {
                let mut stated = stated.iter();
                stated
                    .find(|(own, _)| *own == name)
                    .map(|(_, value)| *value)
            };
            let element = MathElement::read(name, of, text, None);
            MathNode::new(element, styled(Display::InlineMath), Vec::new())
        };
        let strut: &[_] = &[("width", "10px"), ("height", "500px"), ("depth", "0px")];
        let children = vec![
            element("mo", "(", &[]).into(),
            element("mspace", "", strut).into(),
            element("mn", "1", &[]).into(),
        ];
        let row = MathElement::read("math", |_| None, "", None);
        let tree = BoxNode::math(MathNode::new(row, styled(Display::Math), children));
        let faces = FaceSet::new();
        let metrics = BookMetrics::with(&faces);
        let options = Options::new(1000.0, 1000.0);
        let laid = layout(&tree, &metrics, &options, &Limits::DEFAULT).expect("a layout");
        let [run, one] = laid.pages[0].runs.as_slice() else {
            panic!("a fence and a figure");
        };
        assert_eq!((run.text.as_str(), one.text.as_str()), ("(", "1"));
        let Some(Grown::Characters(pieces)) = grown(run, &faces) else {
            panic!("it is built of characters: {run:?}");
        };
        let said: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
        let bars = said.chars().count() - 2;
        let expected = format!("\u{239D}{}\u{239B}", "\u{239C}".repeat(bars));
        assert_eq!(said, expected, "from the foot up");
        assert!(pieces.iter().all(is_symbol));

        // The strut is 500 over a baseline the axis is 22.5 above, so the fence
        // is 955 tall and its middle is on the axis.
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let mut top = one.y + 455.0;
        for piece in &pieces {
            let (high, low) = if piece.text == "\u{239C}" {
                (925.0, 85.0)
            } else {
                (926.0, 293.0)
            };
            let unit = piece.font_size / 1000.0;
            let foot = piece.y + low * unit;
            assert!(near(foot, top), "{piece:?} stands on {top}");
            assert!(near(piece.x, run.x));
            top = piece.y - high * unit;
        }
        assert!(near(top, one.y - 500.0), "the top is at {top}");
    }

    /// 5.1's constants of a face with no `MATH` table, over what Times-Roman
    /// says of itself: an `x` 450 high and an underline 50 thick.
    #[test]
    fn a_face_with_no_table_has_the_fallback_constants() {
        let faces = FaceSet::new();
        let metrics = BookMetrics::with(&faces);
        let constants = metrics.constants(&font(1000.0));
        assert_eq!(constants.axis_height, 225.0);
        assert_eq!(constants.accent_base_height, 450.0);
        assert_eq!(constants.fraction_rule_thickness, 50.0);
        assert_eq!(constants.radical_rule_thickness, 50.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script offsets the published metrics have no field for are the
    /// stand-ins' own, whose advances are the standard faces'.
    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_standard_faces_script_offsets_are_their_stand_ins() {
        for face in Face::all() {
            let sfnt = stand_in(face).expect("a stand-in");
            let units = f64::from(sfnt.units_per_em);
            let (own, stated) = (measures(sfnt, units, 1.0), standard_measures(face, units));
            assert_eq!(own.subscript_offset, stated.subscript_offset, "{face:?}");
            assert_eq!(
                own.superscript_offset, stated.superscript_offset,
                "{face:?}"
            );
        }
    }

    /// The ink of a curve reaches where it turns and not to its control
    /// points, by arithmetic: a quadratic between two feet turns at half its
    /// control's height, a cubic at three quarters of its two, and one whose
    /// controls are either side of it at 300·t(1 − t)(1 − 2t) for t = (3 ∓
    /// √3)/6, which is 50/√3.
    #[test]
    fn an_outlines_extent_is_where_its_curves_turn() {
        let curve = |c1y: f64, c2y: f64| Segment::CurveTo {
            c1x: 0.0,
            c1y,
            c2x: 10.0,
            c2y,
            x: 10.0,
            y: 0.0,
        };
        let of = |segments: Vec<Segment>| extent(&Outline { segments });
        let start = Segment::MoveTo { x: 0.0, y: 0.0 };
        let turned = 50.0 / 3.0f64.sqrt();
        for (drawn, (low, high)) in [
            (
                Segment::QuadTo {
                    cx: 5.0,
                    cy: 100.0,
                    x: 10.0,
                    y: 0.0,
                },
                (0.0, 50.0),
            ),
            (curve(100.0, 100.0), (0.0, 75.0)),
            (curve(100.0, -100.0), (-turned, turned)),
            (curve(-60.0, -60.0), (-45.0, 0.0)),
            (Segment::LineTo { x: 5.0, y: -7.0 }, (-7.0, 0.0)),
        ] {
            let found = of(vec![start, drawn, Segment::Close]).expect("ink");
            assert!((found.0 - low).abs() < 1e-9, "{drawn:?}: {found:?}");
            assert!((found.1 - high).abs() < 1e-9, "{drawn:?}: {found:?}");
        }
        // A contour that goes nowhere has no ink, nor has its start.
        assert_eq!(of(vec![Segment::MoveTo { x: 0.0, y: 900.0 }]), None);
    }
}
