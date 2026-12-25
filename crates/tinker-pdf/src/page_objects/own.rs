//! The glyphs of the program a font embeds: what says which of them a text is drawn
//! by, and which of them the program holds (`docs/design/text-editing.md`, "The font a
//! word is set in").
//!
//! A program that was cut to what a document shows has kept its glyphs and not always
//! what chooses among them. A face it was cut from has that, and numbers the glyphs as
//! the program does; which face that is is proven glyph by glyph
//! ([`tinker_pdf_font::glyphs_kept`]).

use std::collections::BTreeSet;
use std::ops::Range;

use tinker_pdf_font::{face_facts, glyphs_kept, Cff, Sfnt, Type1};
use tinker_pdf_shape::bidi::{mirror, Level};
use tinker_pdf_shape::shape::ColumnMetrics;
use tinker_pdf_shape::shape::Run;
use tinker_pdf_shape::unicode::default_ignorable;
use tinker_pdf_shape::{Orientation, Plans, ShapedGlyph, Shaper, Tag};

use super::clusters::{is_drawn_over, leans_on_others, stands_otherwise};
use super::codes::marks_nothing;
use super::faces::Down;
use super::setting::Said;
use crate::embed::licence;
use crate::shaping::{at_size, cluster_texts};
use crate::{FontFormat, FontMetrics};

const TAG_CFF: u32 = u32::from_be_bytes(*b"CFF ");

/// The tables that say which glyph a letter is drawn by beside others, and those that
/// say where a mark stands on one: OpenType's, AAT's and Graphite's.
const JOINING: [u32; 3] = [
    u32::from_be_bytes(*b"GSUB"),
    u32::from_be_bytes(*b"morx"),
    u32::from_be_bytes(*b"Silf"),
];
const PLACING: [u32; 3] = [
    u32::from_be_bytes(*b"GPOS"),
    u32::from_be_bytes(*b"kerx"),
    u32::from_be_bytes(*b"Silf"),
];

/// What has a face draw every letter by a glyph of its own.
const NO_LIGATURES: [(Tag, u32); 2] = [(Tag::new(b"liga"), 0), (Tag::new(b"clig"), 0)];

/// The program a font embeds.
pub(super) struct Program {
    /// Its glyphs, as its tables or its names have them.
    holds: FontMetrics,
    /// The face it was cut from, where one at hand is, and the glyphs of that which it
    /// holds, by their numbers there.
    source: Option<(FontMetrics, BTreeSet<u16>)>,
    plans: Plans,
    /// Whether what says which glyph a text is drawn by has tables of [`JOINING`], and
    /// whether it has any of [`PLACING`].
    joins: bool,
    places: bool,
    /// The CID of each glyph of a CFF program keyed by them (9.7.4.2), by the glyph.
    cids: Vec<u16>,
}

/// Characters of a text drawn together, and the glyphs that draw them.
pub(super) struct Cluster {
    /// The characters, by their bytes in the text.
    pub(super) of: Range<usize>,
    /// In the order they read; `None` where nothing says which they are.
    pub(super) glyphs: Option<Vec<OwnGlyph>>,
}

impl Cluster {
    /// Whether the program holds all of its glyphs.
    fn is_held(&self) -> bool {
        let glyphs = self.glyphs.as_ref();
        glyphs.is_some_and(|glyphs| glyphs.iter().all(|glyph| glyph.id.is_some()))
    }

    /// Its glyphs, where the program holds all of them.
    pub(super) fn held(self) -> Option<Vec<OwnGlyph>> {
        self.is_held().then_some(self.glyphs).flatten()
    }
}

/// A glyph that what says which glyphs draw a text has for some of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OwnGlyph {
    /// Which it is of the program; `None` where that does not hold it.
    pub(super) id: Option<u16>,
    /// Which it is of the face the program was cut from, or else of the program.
    pub(super) of: u16,
    /// What it stands for: nothing where another of the same characters has it.
    pub(super) text: String,
    /// Whether it stands for nothing of the text at all.
    pub(super) inserted: bool,
    /// How wide it is, in thousandths of an em.
    pub(super) width: f64,
    /// How it goes down a column, where it is set down one and something says that.
    pub(super) down: Option<Down>,
    /// How far on from where it would be drawn by itself it is, in ems, how much
    /// further on than by itself what comes after it is, and how far it is off the
    /// baseline.
    pub(super) offset: f64,
    pub(super) further: f64,
    pub(super) rise: f64,
}

impl Program {
    /// That of these `bytes`, cut from the first of `faces` it is proven to be;
    /// `None` for one no reader takes.
    pub(super) fn of<'f>(
        bytes: &[u8],
        faces: impl IntoIterator<Item = &'f FontMetrics>,
    ) -> Option<Program> {
        let holds = FontMetrics::from_bytes(bytes.to_vec()).ok()?;
        let mut faces = faces.into_iter();
        let source = faces.find_map(|face| {
            let kept = glyphs_kept(bytes, &face.program()?).ok()?;
            Some((face.clone(), kept))
        });
        let says = source.as_ref().map_or(&holds, |(face, _)| face);
        let program = says.sfnt();
        let sfnt = program.as_deref().and_then(Sfnt::parse);
        let has = |tables: &[u32]| {
            let mut tables = tables.iter();
            tables.any(|tag| sfnt.as_ref().is_some_and(|sfnt| sfnt.table(*tag).is_some()))
        };
        let (joins, places) = (has(&JOINING), has(&PLACING));
        drop(sfnt);
        drop(program);
        Some(Program {
            cids: cids(says),
            holds,
            source,
            plans: Plans::new(),
            joins,
            places,
        })
    }

    /// What says which of its glyphs a text is drawn by: the face it was cut from, or
    /// the program itself.
    fn says(&self) -> &FontMetrics {
        self.source.as_ref().map_or(&self.holds, |(face, _)| face)
    }

    /// Whether that is a face it is proven to be cut from.
    pub(super) fn is_proven(&self) -> bool {
        self.source.is_some()
    }

    /// The face it is proven to be cut from, where that may be embedded and cut
    /// (9.9.1).
    pub(super) fn grows_from(&self) -> Option<&FontMetrics> {
        let (face, _) = self.source.as_ref()?;
        let facts = face_facts(&face.program()?).unwrap_or_default();
        licence(facts.fs_type).is_ok().then_some(face)
    }

    /// How its glyphs are told apart: as those of what says so are.
    pub(super) fn format(&self) -> FontFormat {
        self.says().format()
    }

    /// The glyph `character` is drawn by where nothing beside it says otherwise, held
    /// or not.
    pub(super) fn glyph_for(&self, character: char) -> Option<u16> {
        self.says().glyph_for_char(character)
    }

    /// Every character there is a glyph for, with that.
    pub(super) fn characters(&self) -> impl Iterator<Item = (char, u16)> + '_ {
        let characters = self.says().code_points().into_iter();
        characters.filter_map(|c| Some((c, self.glyph_for(c)?)))
    }

    /// The name of `glyph`, held or not, and the glyph of a name.
    pub(super) fn name_of(&self, glyph: u16) -> Option<&str> {
        self.says().glyph_name(glyph)
    }

    pub(super) fn named(&self, name: &str) -> Option<u16> {
        self.says().glyph_for_name(name)
    }

    /// The glyph of each code of one byte in the encoding a Type 1 program has of its own
    /// (9.6.6.2), held or not: the face it was cut from has the same.
    pub(super) fn encoded(&self) -> Vec<(u32, u16)> {
        let bytes = self.says().program();
        let program = bytes.as_deref().and_then(Type1::parse);
        let glyph = |code: u8| Some((u32::from(code), program.as_ref()?.glyph_for_code(code)?));
        (0..=u8::MAX).filter_map(glyph).collect()
    }

    /// Whether `glyph`, one the program holds, is what it draws for a glyph it has not.
    pub(super) fn is_notdef(&self, glyph: u16) -> bool {
        match self.holds.format() {
            FontFormat::Type1 => self.holds.glyph_name(glyph) == Some(".notdef"),
            _ => glyph == 0,
        }
    }

    /// Whether `glyph`, one of the program, is the one `character` is drawn by where
    /// nothing beside it says otherwise, and none ever does.
    pub(super) fn is_plain(&self, character: char, glyph: u16) -> bool {
        let of = self.glyph_for(character);
        let of = of.and_then(|of| self.held(of, marks_nothing(character)));
        of == Some(glyph) && !leans_on_others(character, false)
    }

    /// The CID of `glyph`, where the program itself says one.
    pub(super) fn cid(&self, glyph: u16) -> Option<u32> {
        self.cids.get(usize::from(glyph)).copied().map(u32::from)
    }

    /// Which glyph of the program `glyph` of what says so is, where the program holds
    /// it. `silent` is whether there is nothing to see of what it stands for.
    fn held(&self, glyph: u16, silent: bool) -> Option<u16> {
        match &self.source {
            Some((face, kept)) => {
                kept.get(&glyph)?;
                match self.holds.format() {
                    // Which lists the glyphs it has, and numbers them as it does.
                    FontFormat::Type1 => self.holds.glyph_for_name(face.glyph_name(glyph)?),
                    _ => Some(glyph),
                }
            }
            // What was taken out has left its number, and draws nothing.
            None => {
                let marked = self.holds.glyph_box(glyph);
                let marks =
                    marked.is_some_and(|marked| marked.x0 != marked.x1 || marked.y0 != marked.y1);
                (silent || marks).then_some(glyph)
            }
        }
    }

    /// The bytes `of` of a text as the program draws them, `word` being the word they
    /// are of, by which their letters join, at `size` and down a column or along a
    /// line: every one of them in one cluster.
    pub(super) fn draws(
        &self,
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
        column: bool,
        size: f64,
    ) -> Vec<Cluster> {
        let lacks = |clusters: &[Cluster]| -> usize {
            let lacking = clusters.iter().filter(|cluster| !cluster.is_held());
            lacking.map(|cluster| cluster.of.len()).sum()
        };
        let clusters = self.drawn_with(&[], said, word, of, column, size);
        if lacks(&clusters) == 0 {
            return clusters;
        }
        // It may have the letters of a ligature it lacks.
        let letters = self.letters(said, word, of, column, size);
        match lacks(&letters) < lacks(&clusters) {
            true => letters,
            false => clusters,
        }
    }

    /// The same, every letter by a glyph of its own where its script does not have it
    /// drawn with others.
    pub(super) fn letters(
        &self,
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
        column: bool,
        size: f64,
    ) -> Vec<Cluster> {
        self.drawn_with(&NO_LIGATURES, said, word, of, column, size)
    }

    /// The same, as the face draws it with `settings`.
    fn drawn_with(
        &self,
        settings: &[(Tag, u32)],
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
        column: bool,
        size: f64,
    ) -> Vec<Cluster> {
        let program = self.says().sfnt();
        let Some(sfnt) = program.as_deref().and_then(Sfnt::parse) else {
            return self.lettered(said, of, column);
        };
        let shaper = Shaper::new(&sfnt).with_plans(&self.plans);
        let shaper = at_size(shaper.with_settings(settings), size.abs());
        // What is of the word and not of `of` says how that is drawn; but where it is
        // drawn together with some of it, each is drawn by itself.
        let whole = self.shaped(&shaper, said, word, column);
        let parted = |at: usize| {
            let mut of = whole.iter().map(|cluster| &cluster.of);
            !of.any(|of| of.start < at && at < of.end)
        };
        match parted(of.start) && parted(of.end) {
            true => {
                let within =
                    |cluster: &Cluster| of.start <= cluster.of.start && cluster.of.end <= of.end;
                whole.into_iter().filter(within).collect()
            }
            false => self.shaped(&shaper, said, of, column),
        }
    }

    /// The bytes `of` of a text by `shaper`.
    fn shaped(
        &self,
        shaper: &Shaper<'_>,
        said: &Said<'_>,
        of: &Range<usize>,
        column: bool,
    ) -> Vec<Cluster> {
        // 9.7.4.3: every glyph stands upright in a column.
        let orientation = match column {
            true => Orientation::Upright,
            false => Orientation::Horizontal,
        };
        let mut columns = column.then(|| shaper.column_metrics());
        let mut out = Vec::new();
        for run in said.over(of) {
            let turns = run.level.is_rtl() && !column;
            let run = Run { orientation, ..run };
            let shaped = shaper.shape(said.text, &run);
            let em = f64::from(shaped.units_per_em().max(1));
            let texts = cluster_texts(said.text, &shaped);
            let glyphs: Vec<(&ShapedGlyph, &str)> = shaped.glyphs().iter().zip(texts).collect();
            // The first has what the run holds before it too.
            let mut from = run.text.start;
            let mut rest = &glyphs[..];
            while let Some((first, _)) = rest.first() {
                let same = |(glyph, _): &&(&ShapedGlyph, &str)| glyph.cluster == first.cluster;
                let (cluster, after) = rest.split_at(rest.iter().take_while(same).count());
                let next = after
                    .first()
                    .and_then(|(next, _)| usize::try_from(next.cluster).ok());
                let to = next.unwrap_or(run.text.end).clamp(from, run.text.end);
                let text = said.text.get(from..to).unwrap_or_default();
                out.push(Cluster {
                    of: from..to,
                    glyphs: self.drawn(cluster, text, turns, em, columns.as_mut()),
                });
                (from, rest) = (to, after);
            }
            if from < run.text.end {
                // It draws nothing.
                out.push(Cluster {
                    of: from..run.text.end,
                    glyphs: Some(Vec::new()),
                });
            }
        }
        out
    }

    /// The glyphs that `shaped`, whose em is `em` of its units, are, which draw `text`
    /// in a line that `turns`, or does not, or down a column of `columns`.
    fn drawn(
        &self,
        shaped: &[(&ShapedGlyph, &str)],
        text: &str,
        turns: bool,
        em: f64,
        mut columns: Option<&mut ColumnMetrics<'_>>,
    ) -> Option<Vec<OwnGlyph>> {
        let told = |c: char| {
            if is_drawn_over(c) {
                self.places
            } else {
                self.joins
            }
        };
        if text.chars().any(|c| leans_on_others(c, turns) && !told(c)) {
            return None;
        }
        // Of what a column has another glyph for, one that was cut may have lost it.
        let is_told = self.joins || self.source.is_some();
        if columns.is_some() && !is_told && text.chars().any(stands_otherwise) {
            return None;
        }
        let silent = text.chars().all(marks_nothing);
        let mut out = Vec::with_capacity(shaped.len());
        for (glyph, says) in shaped {
            let of = glyph.glyph;
            let id = self.held(of, silent).filter(|_| of != 0);
            match id {
                // What a mark by itself is drawn over is no part of the text.
                None if glyph.inserted => continue,
                None if of == 0 => return None,
                _ => {}
            }
            let ems = |units: i32| f64::from(units) / em;
            let across = self.says().advance(of).unwrap_or_default() / em;
            let down = columns.as_mut().map(|columns| columns.of(of));
            let (offset, further, rise) = match &down {
                None => (
                    ems(glyph.x_offset),
                    ems(glyph.x_advance) - across,
                    ems(glyph.y_offset),
                ),
                // A reader draws it from its position vector, which the shaper's
                // offsets count in; and nothing moves it across.
                Some(down) => (
                    -ems(glyph.y_offset.saturating_add(down.origin_y)),
                    -ems(glyph.y_advance.saturating_add(down.advance)),
                    0.0,
                ),
            };
            let thousandth = |units: i32| (ems(units) * 1000.0).round() as i64;
            out.push(OwnGlyph {
                id,
                of,
                text: (*says).to_owned(),
                inserted: glyph.inserted,
                width: across * 1000.0,
                down: down.and_then(|down| {
                    let [across, up] = [down.origin_x, down.origin_y].map(thousandth);
                    let metrics = [-thousandth(down.advance), across, up];
                    // 9.7.4.3's own, which a font may say otherwise of.
                    let usual = down.synthesized && metrics == [-1000, across, 880];
                    (!usual).then_some(metrics)
                }),
                offset,
                further,
                rise,
            });
        }
        Some(out)
    }

    /// The bytes `of` of a text character by character, by a program that names its
    /// glyphs and shapes nothing.
    fn lettered(&self, said: &Said<'_>, of: &Range<usize>, column: bool) -> Vec<Cluster> {
        let mut out: Vec<Cluster> = Vec::new();
        for run in said.over(of) {
            let turns = run.level.is_rtl() && !column;
            let text = said.text.get(run.text.clone()).unwrap_or_default();
            for (at, c) in text.char_indices() {
                let at = run.text.start + at;
                let end = at + c.len_utf8();
                if default_ignorable(c) {
                    // It goes with what stands before it.
                    match out.last_mut() {
                        Some(before) => {
                            before.of.end = end;
                            let glyph = before.glyphs.as_mut().and_then(|of| of.last_mut());
                            glyph.into_iter().for_each(|glyph| glyph.text.push(c));
                        }
                        None => out.push(Cluster {
                            of: at..end,
                            glyphs: Some(Vec::new()),
                        }),
                    }
                    continue;
                }
                let facing = turns.then(|| mirror(c, Level::RTL)).flatten().unwrap_or(c);
                let is_other = leans_on_others(c, turns) || column && stands_otherwise(c);
                let glyph = self.glyph_for(facing).filter(|_| !is_other);
                out.push(Cluster {
                    of: at..end,
                    glyphs: glyph.map(|of| {
                        let width = self.says().advance_at(of, 1000.0).unwrap_or_default();
                        vec![OwnGlyph {
                            id: self.held(of, marks_nothing(c)),
                            of,
                            text: c.to_string(),
                            inserted: false,
                            width,
                            down: None,
                            offset: 0.0,
                            further: 0.0,
                            rise: 0.0,
                        }]
                    }),
                });
            }
        }
        out
    }
}

/// The CID of each glyph of `program`; none for one not keyed by them.
fn cids(program: &FontMetrics) -> Vec<u16> {
    let read = || {
        let bytes = program.program()?;
        let sfnt = Sfnt::parse(&bytes);
        let table = match &sfnt {
            Some(sfnt) => sfnt.table(TAG_CFF)?,
            None => &bytes,
        };
        let cff = Cff::parse(table).filter(Cff::is_cid)?;
        let glyphs = 0..program.glyph_count();
        Some(glyphs.map_while(|glyph| cff.cid_for_gid(glyph)).collect())
    };
    read().unwrap_or_default()
}

/// The faces its tests have, outside the test module so that the path is from this
/// file's own directory.
#[cfg(test)]
#[path = "../../tests/epub_support/typeface.rs"]
#[allow(
    dead_code,
    reason = "shared with integration tests, which use more of it"
)]
mod typeface;

#[cfg(test)]
mod tests {
    use super::typeface::{Face, Ligature};
    use super::*;
    use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};

    /// The clusters `program` draws the bytes `of` of `text` as, `word` being the word
    /// they are of: each by its characters, and its glyphs' numbers where it has them.
    fn drawn(
        program: &Program,
        text: &str,
        word: &Range<usize>,
        of: &Range<usize>,
    ) -> Vec<(String, Option<Vec<u16>>)> {
        let paragraph = Paragraph::new(text, BaseDirection::LeftToRight);
        let said = Said::of(text, &paragraph);
        let clusters = program.draws(&said, word, of, false, 12.0);
        // They stand one after another, and are the bytes asked for between them.
        let ends = clusters.iter().map(|cluster| cluster.of.end);
        let begins = clusters.iter().map(|cluster| cluster.of.start);
        assert!([of.start]
            .into_iter()
            .chain(ends)
            .eq(begins.chain([of.end])));
        let shown = clusters.into_iter().map(|cluster| {
            let of = cluster.of.clone();
            let glyphs = cluster.held().map(|glyphs| {
                let said: String = glyphs.iter().map(|glyph| &*glyph.text).collect();
                assert_eq!(said, text[of.clone()]);
                glyphs.into_iter().filter_map(|glyph| glyph.id).collect()
            });
            (text[of].to_owned(), glyphs)
        });
        shown.collect()
    }

    /// **Every character asked of a program is in one cluster, in the order they
    /// read**, shown or not: of a whole word or of part of one, which is drawn as the
    /// word is unless some of it is drawn together with what stands outside.
    #[test]
    fn a_program_answers_for_every_character() {
        let face = Face::new("Ligated", " acefin").with_ligature(Ligature {
            first: 'f',
            second: 'i',
            script: *b"latn",
            feature: *b"liga",
        });
        let bytes = face.build();
        let glyph = |c: char| face.glyph_of(c).expect("a glyph");
        let ligature = face.ligature_glyph().expect("the two as one");
        let program = Program::of(&bytes, []).expect("a program");
        let one = |c: char| (c.to_string(), Some(vec![glyph(c)]));
        let both = || ("fi".to_owned(), Some(vec![ligature]));

        let text = "a fine oni";
        let (word, last) = (2..6, 7..10);
        assert_eq!(
            drawn(&program, text, &word, &word),
            [both(), one('n'), one('e')]
        );
        assert_eq!(drawn(&program, text, &word, &(4..6)), [one('n'), one('e')]);
        // The two letters are drawn as one, which neither of these is.
        assert_eq!(drawn(&program, text, &word, &(2..3)), [one('f')]);
        assert_eq!(
            drawn(&program, text, &word, &(3..6)),
            [one('i'), one('n'), one('e')]
        );
        // What it has no glyph for stands among what it has.
        assert_eq!(
            drawn(&program, text, &last, &last),
            [("o".to_owned(), None), one('n'), one('i')]
        );

        // Cut to some letters it draws those, and nothing by a glyph it does not hold:
        // by its own tables, or by those of the face it was cut from.
        let kept = ['f', 'i', 'n', ' '].map(glyph).into_iter().collect();
        let cut = tinker_pdf_font::subset(&bytes, &kept).expect("the face cuts");
        let whole = FontMetrics::from_bytes(bytes).expect("the face reads");
        for faces in [&[][..], std::slice::from_ref(&whole)] {
            let program = Program::of(&cut, faces).expect("a program");
            assert_eq!(program.is_proven(), !faces.is_empty());
            assert_eq!(
                drawn(&program, text, &word, &word),
                [one('f'), one('i'), one('n'), ("e".to_owned(), None)]
            );
        }
    }
}
