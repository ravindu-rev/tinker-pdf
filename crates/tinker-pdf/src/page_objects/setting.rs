//! Text set in a run's style: the glyphs that show it in the order they are
//! drawn, each with what it stands for, the font it is of and where it stands, and
//! the operators that draw them (`docs/design/page-objects.md`, "Text found on a
//! line" and "A character the run's font lacks").

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::{write_operation, Matrix, TextRenderMode, TextState, Token};
use tinker_pdf_cos::{encode_text_string, FontKind};
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{mirror, reorder, BaseDirection, Level, Paragraph};
use tinker_pdf_shape::shape::{itemize, Run};
use tinker_pdf_shape::unicode::{canonical_composite, default_ignorable};
use tinker_pdf_shape::{Orientation, Shaper};

use super::carry::Known;
use super::clusters::{clusters, is_drawn_over, join, leans_on_others, stands_otherwise};
use super::codes::{marks_nothing, Codes, Finds, Lacks, ShownBy, Spelled, LIGATURE};
use super::faces::{em_of, Face, FaceWarning, Lent, Style, Wanted};
use super::gains::{as_read, as_shown, natural, Coded, Place};
use super::own::{Cluster, OwnGlyph, Program};
use super::rewrite::write_matrix;
use super::scope::ReadScope;
use super::stretch::Moves;
use super::{ObjectId, ShownGlyph};
use crate::shaping::{at_size, cluster_texts, spans_stated, Placed};
use crate::DocumentEditor;

/// A font something is shown in that is not its run's own.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Other {
    /// One of those added, by its place among them.
    Added(usize),
    /// Another one of the paragraph, by the name the stream has for it.
    Named(Rc<[u8]>),
}

/// A glyph of a text as it is set.
#[derive(Clone, Debug)]
pub(super) struct SetGlyph {
    /// The code that shows it.
    pub(super) code: Spelled,
    /// What it stands for in the text.
    pub(super) text: String,
    /// Where in the text that begins.
    pub(super) cluster: usize,
    /// The font it is of; `None` for the run's own.
    pub(super) font: Option<Other>,
    /// How many ems of the run's own font one of that is.
    pub(super) em: f64,
    /// How far it moves the pen.
    pub(super) moves: Moves,
    /// The number before it (9.4.3), in thousandths of an em of its font: none where it
    /// stands where the pen is.
    before: f64,
    /// Whether it is drawn and stands for nothing.
    inserted: bool,
    /// Whether its code reads as it does only where a string begins with it.
    apart: bool,
    /// How far off the baseline it stands, in ems.
    pub(super) rise: f64,
    /// Whether the run's own font has yet to say something of the code.
    gained: bool,
    /// Where its face has it stand; `None` for one of the run's own font by its code
    /// alone, which stands where the pen is and is followed by the next where it leaves
    /// it.
    stands: Option<Stands>,
    /// Whether nothing parts it from the glyph drawn after it.
    joined: bool,
}

impl SetGlyph {
    /// Whether it is white space of a column that no font at hand shows, which only
    /// parts what stands above and under it.
    fn is_gap(&self) -> bool {
        self.code.bytes.is_empty()
    }

    /// Whether it is drawn and stands for something.
    fn says(&self) -> bool {
        !self.is_gap() && !self.inserted && !self.text.is_empty()
    }

    /// Where it stands with the pen at `pen` before it, in the state `text`.
    fn placed(&self, text: &TextState, pen: &Matrix, vertical: bool) -> Matrix {
        match self.before == 0.0 {
            true => *pen,
            false => text.adjusted(pen, self.before * self.em, vertical),
        }
    }
}

/// The texts to be stated of `glyphs`, one after another as they are drawn: of those that
/// together read otherwise than the text they stand for (14.9.4).
fn stated(glyphs: &[&SetGlyph]) -> Vec<(Range<usize>, String)> {
    let placed = glyphs.iter().map(|glyph| Placed {
        id: 0,
        text: glyph.text.clone(),
        x: 0.0,
        rise: 0.0,
        inserted: glyph.inserted,
        cluster: u32::try_from(glyph.cluster).unwrap_or(u32::MAX),
    });
    let reads: Vec<String> = glyphs.iter().map(|g| g.code.reads.clone()).collect();
    spans_stated(&placed.collect::<Vec<_>>(), &reads)
}

/// Where a glyph stands along a line, or down a column, in ems.
#[derive(Clone, Copy, Debug)]
struct Stands {
    /// How far on from the pen it is drawn.
    offset: f64,
    /// How far on what comes after it is, no spacing counted.
    advance: f64,
}

/// A text set on one line, or down a column.
#[derive(Clone, Debug, Default)]
pub(super) struct Set {
    /// In the order they are drawn: left to right, or down.
    pub(super) glyphs: Vec<SetGlyph>,
    /// How far on from where the last of them leaves the pen the text ends, in
    /// ems.
    off: f64,
    /// What of the text the run's own font does not show, in the order it reads.
    elsewhere: Vec<Elsewhere>,
}

impl Set {
    /// Where the pen is after it, shown from `pen` in the state `text`.
    pub(super) fn after(&self, text: &TextState, pen: Matrix, vertical: bool) -> Matrix {
        self.shown().fold(pen, |pen, glyph| {
            let pen = glyph.placed(text, &pen, vertical);
            glyph.moves.after(text, &pen, vertical)
        })
    }

    /// Where each of its glyphs is placed, shown from `pen` in the state `text`; none that
    /// is a gap.
    pub(super) fn placed(&self, text: &TextState, pen: Matrix, vertical: bool) -> Vec<Matrix> {
        let mut pen = pen;
        let places = self.shown().map(|glyph| {
            let place = glyph.placed(text, &pen, vertical);
            pen = glyph.moves.after(text, &place, vertical);
            place
        });
        places.collect()
    }

    /// Its glyphs that are placed, and the texts stated for some of them, each by which of
    /// them it is for.
    pub(super) fn reads(&self) -> (Vec<&SetGlyph>, Vec<(Range<usize>, String)>) {
        let shown: Vec<&SetGlyph> = self.shown().collect();
        let stated = stated(&shown);
        (shown, stated)
    }

    /// How long it is in ems: as far as it moves the pen, less the spacing after
    /// the last glyph.
    pub(super) fn length(&self, text: &TextState, vertical: bool) -> f64 {
        let last = self.spans(text, vertical).last().copied();
        last.map_or(self.off, |(_, to)| to + self.off)
    }

    /// From where to where each of its glyphs is that is placed, in ems from where it
    /// begins: as far as that moves the pen, less the spacing after it.
    pub(super) fn spans(&self, text: &TextState, vertical: bool) -> Vec<(f64, f64)> {
        let along = |place: &Matrix| match vertical {
            true => -place.f,
            false => place.e / text.horizontal_scale,
        };
        let places = self.placed(text, Matrix::IDENTITY, vertical);
        let spans = self.shown().zip(places).map(|(glyph, place)| {
            let word = match glyph.moves.spaced {
                true => text.word_spacing,
                false => 0.0,
            };
            let spacing = (text.char_spacing + word) * if vertical { -1.0 } else { 1.0 };
            let after = along(&glyph.moves.after(text, &place, vertical));
            (along(&place) / text.size, (after - spacing) / text.size)
        });
        spans.collect()
    }

    /// Its glyphs but for the gaps, which nothing shows.
    pub(super) fn shown(&self) -> impl Iterator<Item = &SetGlyph> {
        self.glyphs.iter().filter(|glyph| !glyph.is_gap())
    }

    /// Whether it is white space alone that nothing shows.
    pub(super) fn is_gap(&self) -> bool {
        !self.glyphs.is_empty() && self.shown().next().is_none()
    }

    /// The same, the last of its glyphs as they read standing for `gap` as well, white space
    /// that nothing shows, after what it does already; or the first, before that.
    pub(super) fn saying(&self, gap: &str, is_after: bool) -> Set {
        let mut set = self.clone();
        let says = set.glyphs.iter_mut().filter(|glyph| glyph.says());
        if is_after {
            if let Some(last) = says.max_by_key(|glyph| glyph.cluster) {
                last.text.push_str(gap);
            }
        } else if let Some(first) = says.min_by_key(|glyph| glyph.cluster) {
            first.text.insert_str(0, gap);
        }
        set
    }

    /// The fonts it is shown in besides the run's own, each with how many ems of that one
    /// of it is.
    pub(super) fn fonts(&self) -> impl Iterator<Item = (&Other, f64)> + '_ {
        let glyphs = self.glyphs.iter();
        glyphs.filter_map(|glyph| Some((glyph.font.as_ref()?, glyph.em)))
    }

    /// Whether it is shown by codes the run's own font has yet to say something of.
    pub(super) fn gains(&self) -> bool {
        self.glyphs.iter().any(|glyph| glyph.gained)
    }

    /// What its caller may want to know of it, where the run `object` shows it.
    pub(super) fn warnings(&self, object: &ObjectId) -> Vec<FaceWarning> {
        let elsewhere = self.elsewhere.iter();
        elsewhere.map(|of| of.warning(object)).collect()
    }
}

/// Some of a text that is not shown in its run's own font.
#[derive(Clone, Debug)]
struct Elsewhere {
    text: String,
    /// The face that draws it, by its name, where one does.
    face: Option<String>,
}

impl Elsewhere {
    /// What the caller may want to know of it, where the run `object` shows it.
    fn warning(&self, object: &ObjectId) -> FaceWarning {
        let (object, text) = (object.clone(), self.text.clone());
        match self.face.clone() {
            Some(face) => FaceWarning::Fallback { object, text, face },
            None => FaceWarning::NotDrawn { object, text },
        }
    }
}

/// Characters of a text not shown in its run's own font, by their bytes in it, and
/// the face that draws them, where one does.
pub(super) type Share = (Range<usize>, Option<Rc<Face>>);

/// What the caller may want to know of `shares` of `text`, which the run `object`
/// shows.
pub(super) fn warnings(text: &str, shares: Vec<Share>, object: &ObjectId) -> Vec<FaceWarning> {
    let told = told(text, shares).into_iter();
    told.map(|of| of.warning(object)).collect()
}

/// What `shares` of `text` come to, in the order they read: those of one face with
/// nothing to see between them are one, and one with nothing to see is none.
fn told(text: &str, mut shares: Vec<Share>) -> Vec<Elsewhere> {
    let nothing = |of: Range<usize>| text.get(of).is_none_or(|of| of.chars().all(marks_nothing));
    // A soft hyphen by itself is shown where a line ends in it.
    let hyphen = |of: Range<usize>| text.get(of).is_some_and(|of| of.chars().eq([SOFT_HYPHEN]));
    shares.retain(|(of, _)| !nothing(of.clone()) || hyphen(of.clone()));
    crate::sort::by_key(&mut shares, |(of, _)| of.start);
    let mut joined: Vec<Share> = Vec::new();
    for (of, face) in shares {
        let by = |face: &Option<Rc<Face>>| face.as_ref().map(Rc::as_ptr);
        let last = joined
            .last_mut()
            .filter(|(last, last_by)| by(last_by) == by(&face) && nothing(last.end..of.start));
        match last {
            Some((last, _)) => last.end = of.end,
            None => joined.push((of, face)),
        }
    }
    let told = joined.into_iter().map(|(of, face)| Elsewhere {
        text: text.get(of).unwrap_or_default().to_owned(),
        face: face.map(|face| face.name.clone()),
    });
    told.collect()
}

/// A text being set, and what is worked out of it where a face shapes some of it.
pub(super) struct Said<'t> {
    pub(super) text: &'t str,
    paragraph: &'t Paragraph,
    /// Its runs of one script and level.
    runs: OnceCell<Vec<Run>>,
}

impl<'t> Said<'t> {
    /// `text`, which goes the way `paragraph` has it.
    pub(super) fn of(text: &'t str, paragraph: &'t Paragraph) -> Said<'t> {
        Said {
            text,
            paragraph,
            runs: OnceCell::new(),
        }
    }

    /// Its runs of one script and level, as far as they are in its bytes `of`.
    pub(super) fn over(&self, of: &Range<usize>) -> Vec<Run> {
        let runs = self.runs.get_or_init(|| itemize(self.text, self.paragraph));
        let runs = runs.iter().filter_map(|run| {
            let text = run.text.start.max(of.start)..run.text.end.min(of.end);
            (!text.is_empty()).then(|| Run {
                text,
                ..run.clone()
            })
        });
        runs.collect()
    }
}

/// Some of a text, and what of its run's own font shows it.
pub(super) enum Shows {
    /// Glyphs of the program the font embeds, each with the code that shows it, where
    /// one does.
    Glyphs(Vec<(OwnGlyph, Option<Spelled>)>),
    /// Codes, each with what it stands for.
    Codes(Vec<(Spelled, String)>),
    /// Nothing: this character.
    Nothing(char),
}

/// What shows a cluster, or as much of it as anything does.
enum By {
    /// Glyphs of the run's own font.
    Own(Vec<SetGlyph>),
    Face(Rc<Face>),
    /// The name of its character, in a font of names.
    Name,
}

/// How large the font of a setter is beside the one of the run that shows what it sets.
struct Worn {
    /// Its name.
    name: Rc<[u8]>,
    /// How many ems of the run's font one of it is, and one of any font but those two.
    em: f64,
    others: f64,
}

/// What sets texts as a run shows its own.
pub(super) struct Setter<'s> {
    resources: &'s ReadScope<'s>,
    /// The run's font, by its name there.
    name: &'s [u8],
    text: Cow<'s, TextState>,
    /// Where it is not the run's, but another one of the paragraph that the run is to show
    /// something in.
    worn: Option<Worn>,
    vertical: bool,
    /// The font's ways to show a text.
    finds: Finds,
    /// Whether what the run shows is seen: a procedure is drawn whatever the
    /// rendering mode (9.3.6).
    drawn: bool,
    /// Whether word spacing goes with a space the font shows (9.3.3).
    spaces: bool,
    /// How many ems of any other font one of this one is.
    em: f64,
    /// The language of what the run shows.
    language: Option<String>,
    /// How its font looks, once that is asked: it takes the width of every code.
    style: OnceCell<Style>,
    known: &'s Known,
    /// What has the font, where that can be given something.
    editor: Option<&'s DocumentEditor>,
    /// Whether it is only asked what of a text the font shows, by any glyph or by none that a
    /// column has another for.
    asks: Option<bool>,
}

impl<'s> Setter<'s> {
    /// What sets a text in the state `text`, whose font `resources` name, as the
    /// glyphs `own` of a run in it are; `None` where there is no such font.
    /// `language` is that of what the run shows.
    pub(super) fn of(
        resources: &'s ReadScope<'s>,
        text: &'s TextState,
        vertical: bool,
        own: impl IntoIterator<Item = &'s ShownGlyph>,
        language: Option<String>,
        known: &'s Known,
    ) -> Option<Setter<'s>> {
        let name = text.font.as_deref()?;
        let text = Cow::Borrowed(text);
        Setter::in_font(resources, name, text, vertical, own, language, known)
    }

    /// The same in the font `name`, whichever the state says.
    fn in_font(
        resources: &'s ReadScope<'s>,
        name: &'s [u8],
        text: Cow<'s, TextState>,
        vertical: bool,
        own: impl IntoIterator<Item = &'s ShownGlyph>,
        language: Option<String>,
        known: &'s Known,
    ) -> Option<Setter<'s>> {
        let (font, _) = resources.named_font(name)?;
        let seen = text.render_mode != TextRenderMode::Invisible;
        let column = vertical.then(|| known.program(resources, name)).flatten();
        let finds = resources.codes(name, |codes| codes.finds(own, seen).down(column))?;
        // Twice, as a code that is cut short may read otherwise.
        let spaces = font.decode(b"  ");
        let em = match font.kind() {
            FontKind::Type3 => resources.codes(name, |codes| {
                *codes.em.get_or_init(|| {
                    em_of(codes.characters().map(|(c, code)| {
                        let moves = Moves::of(resources, name, code, false, 1.0, vertical);
                        (c, moves.advance)
                    }))
                })
            })?,
            _ => 1.0,
        };
        Some(Setter {
            resources,
            name,
            text,
            worn: None,
            vertical,
            finds,
            drawn: seen || font.kind() == FontKind::Type3,
            spaces: spaces.len() == 2 && spaces.iter().all(|code| code.takes_word_spacing()),
            em,
            language,
            style: OnceCell::new(),
            known,
            editor: None,
            asks: None,
        })
    }

    /// What sets a text in `name`, another font of the paragraph, as the run this sets as is
    /// to show it: as large as that has any font but its own.
    pub(super) fn beside(&self, name: &'s [u8]) -> Option<Setter<'s>> {
        let text = Cow::Owned(TextState::clone(&self.text));
        let language = self.language.clone();
        let (resources, vertical, known) = (self.resources, self.vertical, self.known);
        let setter = Setter::in_font(resources, name, text, vertical, [], language, known);
        let mut setter = setter?;
        let em = self.em / setter.em;
        setter.text.to_mut().size *= em;
        setter.worn = Some(Worn {
            name: Rc::from(name),
            em,
            others: self.em,
        });
        setter.editor = self.editor;
        em.is_normal().then_some(setter)
    }

    fn style(&self) -> &Style {
        let style = || Style::of(self.resources, self.name, self.language.clone());
        self.style.get_or_init(style)
    }

    /// Whether its font is bold, and whether it is slanted.
    pub(super) fn looks(&self) -> (bool, bool) {
        self.style().looks()
    }

    /// Whether what it sets is to be seen.
    pub(super) fn is_seen(&self) -> bool {
        self.finds.seen
    }

    /// The same, for an edit of what `editor` has: the font gains what it lacks for
    /// glyphs of its own.
    pub(super) fn editing(self, editor: &'s DocumentEditor) -> Setter<'s> {
        Setter {
            editor: Some(editor),
            ..self
        }
    }

    /// The same, where the runs around the one a text is set beside show what `around`
    /// has, in the same font.
    pub(super) fn among(self, around: Rc<ShownBy>) -> Setter<'s> {
        Setter {
            finds: self.finds.among(around),
            ..self
        }
    }

    /// The program the font embeds, where something is known to say which of its
    /// glyphs a text is drawn by.
    fn program(&self) -> Option<Rc<Program>> {
        let (name, resources) = (self.name, self.resources);
        let program = self.known.program(resources, name)?;
        let believed = || {
            let believes = |codes: &Codes| codes.believes(&program, name, resources);
            resources.codes(name, believes) == Some(true)
        };
        (program.is_proven() || believed()).then_some(program)
    }

    /// What the run's own font shows of the bytes `of` of a text, which are of the
    /// word `word` of it, in the order they read: by the glyphs of its program, as far
    /// as something says which and it holds them, and else by its codes.
    pub(super) fn in_own(
        &mut self,
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
    ) -> Vec<Shows> {
        let program = self.program();
        let nothing = || {
            vec![Cluster {
                of: of.clone(),
                glyphs: None,
            }]
        };
        let clusters = program.as_ref().map_or_else(nothing, |program| {
            program.draws(said, word, of, self.vertical, self.size())
        });
        let mut out = Vec::new();
        // What none of its glyphs shows, as far as that goes on.
        let mut open: Option<Range<usize>> = None;
        for cluster in clusters {
            let of = cluster.of.clone();
            let glyphs = program.as_ref().zip(cluster.held());
            let Some((program, glyphs)) = glyphs else {
                let from = open.map_or(of.start, |open| open.start);
                open = Some(from..of.end);
                continue;
            };
            if let Some(open) = open.take() {
                out.append(&mut self.by_codes(said, &open));
            }
            let text = said.text.get(of).unwrap_or_default();
            out.push(Shows::Glyphs(self.coded(program, text, glyphs)));
        }
        if let Some(open) = open {
            out.append(&mut self.by_codes(said, &open));
        }
        out
    }

    /// `glyphs` of `program`, which draw `text`, each with its code.
    fn coded(
        &self,
        program: &Program,
        text: &str,
        glyphs: Vec<OwnGlyph>,
    ) -> Vec<(OwnGlyph, Option<Spelled>)> {
        let (name, resources) = (self.name, self.resources);
        if let [glyph] = &glyphs[..] {
            if let Some((code, id)) = self.as_shown(program, text, glyph) {
                let shown = OwnGlyph {
                    id: Some(id),
                    text: text.to_owned(),
                    ..glyph.clone()
                };
                return vec![(shown, Some(code))];
            }
        }
        let coded = glyphs.into_iter().map(|glyph| {
            let showing =
                |codes: &Codes| codes.showing(glyph.id?, &glyph.text, program, name, resources);
            let code = resources.codes(name, showing).flatten();
            (glyph, code)
        });
        coded.collect()
    }

    /// The code that glyphs shown already have for `text`, and which glyph of `program`
    /// that is, where `glyph` alone draws it: a character that nothing beside it
    /// changes is shown as it is already, by a small capital or a figure of another
    /// style where the text has those, and a mark of a column as it stands there.
    fn as_shown(&self, program: &Program, text: &str, glyph: &OwnGlyph) -> Option<(Spelled, u16)> {
        let mut characters = text.chars();
        let only = characters.next().filter(|_| characters.next().is_none())?;
        let is_plain = glyph.id.is_some_and(|id| program.is_plain(only, id));
        let is_alone = is_plain || self.vertical && stands_otherwise(only);
        let code = self.finds.shown(text).filter(|_| is_alone)?;
        let glyphs = self.resources.stated_glyphs(self.name, [code.code]);
        Some((code.clone(), glyphs.first()?.1))
    }

    /// The glyphs of the run's own program that show the characters `places` of
    /// `characters`, which are of the bytes `word` of the text or a word by themselves,
    /// in the order they read: by where each stretch of them that shows all or nothing
    /// begins, and up to which character it goes. `begins` is where a stretch may
    /// begin.
    fn by_glyphs(
        &self,
        said: &Said<'_>,
        word: Option<&Range<usize>>,
        characters: &[(usize, char)],
        places: Range<usize>,
        begins: &[usize],
    ) -> BTreeMap<usize, (usize, Vec<SetGlyph>)> {
        let mut out = BTreeMap::new();
        // Which glyph is shown says nothing where none is seen.
        let editor = self.editor.filter(|_| self.finds.seen);
        let Some((editor, program)) = editor.zip(self.program()) else {
            return out;
        };
        let of = bytes_of(said, characters, &places);
        let word = word.unwrap_or(&of);
        let (column, size) = (self.vertical, self.size());
        let clusters = program.draws(said, word, &of, column, size);
        for group in groups(said, characters, begins, places, clusters) {
            let Group { places, glyphs } = group;
            let shown = |glyphs| self.owned(editor, &program, glyphs);
            if let Some(glyphs) = glyphs.and_then(shown) {
                out.insert(places.start, (places.end, glyphs));
            } else if places.len() > 1 {
                // There may be codes for the letters of a ligature that has none.
                let part = bytes_of(said, characters, &places);
                let letters = program.letters(said, word, &part, column, size);
                for Group { places, glyphs } in groups(said, characters, begins, places, letters) {
                    if let Some(glyphs) = glyphs.and_then(shown) {
                        out.insert(places.start, (places.end, glyphs));
                    }
                }
            }
        }
        out
    }

    /// `glyphs` of the run's own `program`, or of the face it was cut from, each with
    /// where in the text what it stands for begins, by codes of the font; `None` where
    /// that has none for one of them and can gain none.
    fn owned(
        &self,
        editor: &DocumentEditor,
        program: &Rc<Program>,
        glyphs: Vec<(usize, OwnGlyph)>,
    ) -> Option<Vec<SetGlyph>> {
        let (resources, name, vertical) = (self.resources, self.name, self.vertical);
        if let [(cluster, glyph)] = &glyphs[..] {
            let shown = self.as_shown(program, &glyph.text, glyph);
            let coded = shown.and_then(|(code, _)| as_shown(resources, name, code, vertical));
            if let Some(coded) = coded {
                return Some(vec![self.own_glyph(glyph.clone(), coded, *cluster)]);
            }
        }
        let read = glyphs.iter().map(|(_, glyph)| {
            let held = glyph.id.is_some();
            held.then(|| as_read(resources, name, program, glyph, vertical))
                .flatten()
        });
        let read: Vec<Option<(Coded, bool)>> = read.collect();
        let says_all = |read: &Option<(Coded, bool)>| read.as_ref().is_some_and(|(_, all)| *all);
        let wanting = glyphs.iter().zip(&read).filter(|(_, read)| !says_all(read));
        let wanting: Vec<OwnGlyph> = wanting.map(|((_, glyph), _)| glyph.clone()).collect();
        let place = Place {
            editor,
            resources,
            name,
            program,
            vertical,
            asks: self.asks.is_some(),
        };
        let lent = match wanting.is_empty() {
            true => None,
            false => self.known.gains.lend(&place, &wanting),
        };
        let mut lent = lent.map(Vec::into_iter);
        let shown = glyphs
            .into_iter()
            .zip(read)
            .map(|((cluster, glyph), read)| {
                let read = match (&mut lent, says_all(&read)) {
                    (Some(lent), false) => lent.next(),
                    _ => read.map(|(coded, _)| coded),
                };
                Some(self.own_glyph(glyph, read?, cluster))
            });
        shown.collect()
    }

    /// `glyph` of the run's own program by the code of `coded`, for what begins at
    /// `cluster` in the text.
    fn own_glyph(&self, glyph: OwnGlyph, coded: Coded, cluster: usize) -> SetGlyph {
        let own = natural(&glyph, self.vertical).filter(|_| !coded.stated);
        let ends = own.unwrap_or(coded.width) / if self.vertical { -1000.0 } else { 1000.0 };
        SetGlyph {
            moves: Moves {
                advance: coded.width / 1000.0 * self.text.size,
                spaced: coded.code.takes_word_spacing(),
                procedure: false,
            },
            code: coded.code,
            text: glyph.text,
            cluster,
            font: None,
            em: 1.0,
            before: 0.0,
            inserted: glyph.inserted,
            apart: false,
            rise: glyph.rise,
            gained: coded.gained,
            stands: Some(Stands {
                offset: glyph.offset,
                advance: ends + glyph.further,
            }),
            joined: false,
        }
    }

    /// Up to which of `characters`, from the cluster of `begins` that begins at `from`
    /// on, the codes of the run's own font show nothing.
    fn gap(
        &mut self,
        characters: &[(usize, char)],
        from: usize,
        begins: &[usize],
        turns: bool,
    ) -> usize {
        let after = |at: usize| {
            let after = begins.partition_point(|begin| *begin <= at);
            begins.get(after).copied().unwrap_or(characters.len())
        };
        let mut until = after(from);
        while until < characters.len() {
            let end = after(until);
            let (_, shown, _) = self.own(characters, until, begins, turns);
            let composed = |of: &mut Self| of.composed(&characters[until..end], turns).is_some();
            if shown > until || composed(self) {
                break;
            }
            until = end;
        }
        until
    }

    /// What the codes of the run's own font show of the bytes `of` of a text.
    fn by_codes(&mut self, said: &Said<'_>, of: &Range<usize>) -> Vec<Shows> {
        let mut out = Vec::new();
        for run in said.over(of) {
            let turns = run.level.is_rtl() && !self.vertical;
            let text = said.text.get(run.text.clone()).unwrap_or_default();
            let characters = text.char_indices();
            let characters: Vec<(usize, char)> =
                characters.map(|(at, c)| (run.text.start + at, c)).collect();
            let plain: Vec<char> = characters.iter().map(|(_, c)| *c).collect();
            let begins = clusters(&plain);
            let codes = |glyphs: Vec<SetGlyph>| {
                let codes = glyphs.into_iter().map(|glyph| (glyph.code, glyph.text));
                Shows::Codes(codes.collect())
            };
            let mut at = 0;
            while at < characters.len() {
                let (glyphs, until, _) = self.own(&characters, at, &begins, turns);
                if !glyphs.is_empty() {
                    out.push(codes(glyphs));
                }
                let next = begins.partition_point(|begin| *begin <= until);
                let end = begins.get(next).copied().unwrap_or(characters.len());
                let cluster = characters.get(until..end).unwrap_or_default();
                // As much of what goes together there as it shows, or a character.
                let shown = (1..=cluster.len()).rev().find_map(|length| {
                    let (glyphs, shown, _) = self.own(&cluster[..length], 0, &[0], turns);
                    match shown == length {
                        true => Some((glyphs, length)),
                        false => Some((vec![self.composed(&cluster[..length], turns)?], length)),
                    }
                });
                let level =
                    |of: &mut Self| Some((of.level(&plain, until, cluster)?, cluster.len()));
                let shown = shown.or_else(|| level(self));
                at = until;
                match (shown, cluster.first()) {
                    (Some((glyphs, length)), _) => {
                        out.push(codes(glyphs));
                        at += length;
                    }
                    (None, Some((_, c))) => {
                        out.push(Shows::Nothing(*c));
                        at += 1;
                    }
                    (None, None) => {}
                }
            }
        }
        out
    }

    /// The size every font but the run's own is selected at.
    pub(super) fn size(&self) -> f64 {
        self.text.size * self.em
    }

    /// `text`, of a paragraph that goes `direction`: each character in the run's
    /// own font where a code of that shows it or a glyph of its program does, else in
    /// the first face at hand that does, and else by its name.
    ///
    /// # Errors
    ///
    /// The first character of a column that no face draws, and what the run's own
    /// font lacks for it: a code, a glyph where the text is to be seen, or, for a
    /// character whose glyph depends on the ones beside it, the means to say which.
    pub(super) fn set(&mut self, text: &str, direction: BaseDirection) -> Result<Set, Lacks> {
        let paragraph = Paragraph::new(text, direction);
        let line = paragraph.line(0..paragraph.len());
        let characters: Vec<(usize, char)> = text.char_indices().collect();
        // Stretches of one level, in the order they read.
        let mut stretches: Vec<(Level, Range<usize>)> = Vec::new();
        let mut begun = false;
        for (at, (level, (_, c))) in line.levels().iter().zip(&characters).enumerate() {
            // What draws nothing goes with what comes before it, and before
            // anything does with what comes first.
            let silent = default_ignorable(*c);
            match stretches.last_mut() {
                Some((of, places)) if silent || !begun || *of == *level => {
                    if !begun {
                        *of = *level;
                    }
                    places.end = at + 1;
                }
                _ => stretches.push((*level, at..at + 1)),
            }
            begun |= !silent;
        }
        let levels: Vec<Level> = stretches.iter().map(|(level, _)| *level).collect();
        let said = Said::of(text, &paragraph);
        let mut set = Set::default();
        let mut shares = Vec::new();
        for stretch in reorder(&levels) {
            let (level, places) = &stretches[stretch];
            // 9.7.4.3 has a column go down whatever it holds.
            let turns = level.is_rtl() && !self.vertical;
            let characters = characters.get(places.clone()).unwrap_or_default();
            let mut glyphs = self.stretch(&said, None, characters, turns, &mut shares)?;
            tie(&mut glyphs, turns);
            set.glyphs.append(&mut glyphs);
        }
        self.end(&mut set);
        set.elsewhere = told(text, shares);
        Ok(set)
    }

    /// Has each of the glyphs of `set` stand where it is to, and what of its text nothing
    /// shows be stated with what stands beside that.
    fn end(&self, set: &mut Set) {
        self.part(&mut set.glyphs);
        set.off = place(&mut set.glyphs, &self.text, self.vertical, self.spaces);
        fill(&mut set.glyphs);
        let Some(worn) = &self.worn else {
            return;
        };
        // What the run it is for says of itself is in ems of that one's own font.
        set.off *= worn.em;
        for glyph in set.glyphs.iter_mut().filter(|glyph| !glyph.is_gap()) {
            glyph.em = match glyph.font {
                Some(_) => worn.others,
                None => worn.em,
            };
            glyph.rise *= worn.em;
            let own = || Other::Named(Rc::clone(&worn.name));
            glyph.font.get_or_insert_with(own);
        }
    }

    /// The bytes `of` of a text, which are of the word `word` of it and stand at the one
    /// level that `turns` them or does not, as the run's own font shows what it can of
    /// them ([`Setter::in_own`]) and other faces the rest; and what those show.
    ///
    /// # Errors
    ///
    /// Those of [`Setter::set`].
    pub(super) fn piece(
        &mut self,
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
        turns: bool,
    ) -> Result<(Set, Vec<Share>), Lacks> {
        let turns = turns && !self.vertical;
        let characters = characters(said, of);
        let mut shares = Vec::new();
        let mut set = Set {
            glyphs: self.stretch(said, Some(word), &characters, turns, &mut shares)?,
            ..Set::default()
        };
        tie(&mut set.glyphs, turns);
        self.end(&mut set);
        Ok((set, shares))
    }

    /// The hyphen a line ends in where the soft one at the byte `at` of a text is, by the
    /// code of the run's own font for that or as a hyphen that stands for it; and what
    /// other faces show of it.
    ///
    /// # Errors
    ///
    /// Those of [`Setter::set`].
    pub(super) fn hyphen(&mut self, at: usize) -> Result<(Set, Vec<Share>), Lacks> {
        let mut shares = Vec::new();
        let glyphs = match self.next(&[(at, SOFT_HYPHEN)], false) {
            Ok((glyph, _)) => vec![glyph],
            Err(_) => {
                let paragraph = Paragraph::new("-", BaseDirection::LeftToRight);
                let said = Said::of("-", &paragraph);
                let mut glyphs = self.stretch(&said, None, &[(0, '-')], false, &mut shares)?;
                for glyph in &mut glyphs {
                    (glyph.text, glyph.cluster) = (SOFT_HYPHEN.to_string(), at);
                }
                for (of, _) in &mut shares {
                    *of = at..at + SOFT_HYPHEN.len_utf8();
                }
                glyphs
            }
        };
        let mut set = Set {
            glyphs,
            ..Set::default()
        };
        self.end(&mut set);
        Ok((set, shares))
    }

    /// How far on in ems of the run's font a code of this one's for one of `characters` moves
    /// the pen, the spacing after it not counted: the first of them that has one.
    pub(super) fn wide(&mut self, characters: &[char]) -> Option<f64> {
        let code = |c: &char| self.next(&[(0, *c)], false).ok();
        let (glyph, _) = characters.iter().find_map(code)?;
        let sign = if self.vertical { -1.0 } else { 1.0 };
        let em = sign * self.worn.as_ref().map_or(1.0, |worn| worn.em);
        Some(em * glyph.moves.advance / self.text.size).filter(|wide| wide.is_finite())
    }

    /// The glyphs that show `characters`, which stand at one level, in the order
    /// they read; `shares` are told of what the run's own font does not show. The
    /// glyphs of its program come before its codes where they are of the word `word`
    /// of a paragraph.
    fn stretch(
        &mut self,
        said: &Said<'_>,
        word: Option<&Range<usize>>,
        characters: &[(usize, char)],
        turns: bool,
        shares: &mut Vec<Share>,
    ) -> Result<Vec<SetGlyph>, Lacks> {
        let plain: Vec<char> = characters.iter().map(|(_, c)| *c).collect();
        let mut begins = clusters(&plain);
        let mut out = Vec::new();
        // What glyphs of the run's own program show, as far as it was asked.
        let (mut by_glyphs, mut asked) = (BTreeMap::new(), 0);
        if word.is_some() {
            asked = characters.len();
            by_glyphs = self.by_glyphs(said, word, characters, 0..asked, &begins);
        }
        // What one face shows is shaped together, as far as it goes on.
        let mut open: Option<(Rc<Face>, Range<usize>)> = None;
        let mut at = 0;
        while at < characters.len() {
            if let Some((until, glyphs)) = by_glyphs.remove(&at) {
                self.close(said, characters, open.take(), &mut out)?;
                out.extend(glyphs);
                at = until;
                continue;
            }
            // Codes show what is before the next of them.
            let next = by_glyphs.range(at..).next();
            let next = next.map_or(characters.len(), |(next, _)| *next);
            let (glyphs, until, lacks) = self.own(&characters[..next], at, &begins, turns);
            if until > at {
                self.close(said, characters, open.take(), &mut out)?;
                out.extend(glyphs);
                at = until;
                continue;
            }
            let after = begins.partition_point(|begin| *begin <= at);
            let end = begins.get(after).copied().unwrap_or(characters.len());
            let cluster = &characters[at..end];
            if cluster.iter().all(|(_, c)| default_ignorable(*c)) {
                // With nothing to see it goes with what comes before it.
                if let Some((_, places)) = &mut open {
                    places.end = end;
                } else if let Some(before) = out.last_mut() {
                    before.text.extend(cluster.iter().map(|(_, c)| *c));
                }
                at = end;
                continue;
            }
            if at >= asked && begins.binary_search(&at).is_ok() {
                asked = match self.composed(cluster, turns) {
                    Some(_) => end,
                    None => {
                        let until = self.gap(characters, at, &begins, turns);
                        by_glyphs = self.by_glyphs(said, None, characters, at..until, &begins);
                        until
                    }
                };
                if by_glyphs.contains_key(&at) {
                    continue;
                }
            }
            // White space is shown in no other face, but where one goes on over it.
            let blank = |(_, c): &(usize, char)| default_ignorable(*c) || is_blank(*c);
            if let Some(by_any) = self.asks {
                let is_shown = match cluster.iter().all(blank) {
                    true => self.next(&[(cluster[0].0, ' ')], false).is_ok(),
                    false => {
                        let is_composed = self.composed(cluster, turns).is_some();
                        is_composed || by_any && self.level(&plain, at, cluster).is_some()
                    }
                };
                if !is_shown {
                    let (last, c) = cluster[cluster.len() - 1];
                    shares.push((cluster[0].0..last + c.len_utf8(), None));
                }
                at = end;
                continue;
            }
            if cluster.iter().all(blank) {
                let has = |face: &Rc<Face>| cluster.iter().all(|(_, c)| face.has(*c));
                match &mut open {
                    Some((face, places)) if has(face) => places.end = end,
                    _ => {
                        self.close(said, characters, open.take(), &mut out)?;
                        out.push(self.blank(cluster));
                    }
                }
                at = end;
                continue;
            }
            let (mut length, by) = self.elsewhere(&plain, at, cluster, turns);
            let share = |length: usize| {
                let (last, c) = cluster[length - 1];
                cluster[0].0..last + c.len_utf8()
            };
            match by {
                By::Own(glyphs) => {
                    self.close(said, characters, open.take(), &mut out)?;
                    out.extend(glyphs);
                }
                By::Face(face) => {
                    shares.push((share(length), Some(Rc::clone(&face))));
                    match &mut open {
                        Some((of, places)) if Rc::ptr_eq(of, &face) => places.end = at + length,
                        _ => {
                            self.close(said, characters, open.take(), &mut out)?;
                            open = Some((face, at..at + length));
                        }
                    }
                }
                // A font of names goes down no column.
                By::Name if self.vertical => {
                    return Err(lacks.unwrap_or(Lacks::Code(cluster[0].1)));
                }
                By::Name => {
                    self.close(said, characters, open.take(), &mut out)?;
                    let (glyph, shown) = self.named(cluster, turns);
                    out.push(glyph);
                    length = shown;
                    if self.drawn {
                        shares.push((share(length), None));
                    }
                }
            }
            at += length;
            if at < end {
                // What is left of it is looked for as it stands.
                let left = clusters(&plain[at..end]).into_iter();
                begins.splice(after..after, left.map(|begin| at + begin));
            }
        }
        self.close(said, characters, open, &mut out)?;
        Ok(out)
    }

    /// White space the run's own font has no code for, with what goes with it: its
    /// space, or a standard font's where it has none, as far on as the character is
    /// wide. No such font goes down a column, where nothing shows it and what comes next
    /// stands that far on.
    fn blank(&mut self, cluster: &[(usize, char)]) -> SetGlyph {
        let mut seen = cluster.iter().filter(|(_, c)| !default_ignorable(*c));
        let c = seen.next().map_or(' ', |(_, c)| *c);
        let begin = cluster.first().map_or(0, |(at, _)| *at);
        let own = |of: &mut Self, c: char| of.next(&[(begin, c)], false).ok();
        let em = match self.text.size == 0.0 {
            true => 0.0,
            false => 1.0 / self.text.size * if self.vertical { -1.0 } else { 1.0 },
        };
        let wide = blank_width(c).map(|wide| match wide {
            Wide::Ems(ems) => ems * self.em,
            Wide::As(other, ems) => {
                let as_wide = own(self, other).map(|(glyph, _)| glyph.moves.advance * em);
                as_wide.unwrap_or(ems * self.em)
            }
        });
        let text: String = cluster.iter().map(|(_, c)| *c).collect();
        let stands = |advance| Stands {
            offset: 0.0,
            advance,
        };
        let space = match own(self, ' ') {
            Some((space, _)) => space,
            None if !self.vertical => self.named(&[(begin, ' ')], false).0,
            None => SetGlyph {
                code: Spelled {
                    code: 0,
                    bytes: Vec::new(),
                    reads: text.clone(),
                },
                text: text.clone(),
                cluster: begin,
                font: None,
                em: 1.0,
                moves: Moves {
                    advance: 0.0,
                    spaced: false,
                    procedure: false,
                },
                before: 0.0,
                inserted: false,
                apart: false,
                rise: 0.0,
                gained: false,
                stands: Some(stands(SPACE_EMS * self.em)),
                joined: false,
            },
        };
        SetGlyph {
            text,
            stands: wide.map(stands).or(space.stands),
            ..space
        }
    }

    /// As many of `characters` from the one at `from` on as the run's own font
    /// shows, `begins` being where the clusters it shows all or nothing of begin:
    /// their glyphs, up to which character they go, and what the font lacks for the
    /// next.
    fn own(
        &mut self,
        characters: &[(usize, char)],
        from: usize,
        begins: &[usize],
        turns: bool,
    ) -> (Vec<SetGlyph>, usize, Option<Lacks>) {
        // Each with the character after it.
        let mut out: Vec<(SetGlyph, usize)> = Vec::new();
        let mut until = characters.len();
        let mut lacks = None;
        loop {
            let at = out.last().map_or(from, |(_, end)| *end);
            if at >= until {
                break;
            }
            match self.next(&characters[at..until], turns) {
                Ok((glyph, length)) => out.push((glyph, at + length)),
                Err((place, why)) => {
                    lacks = Some(why);
                    // And nothing before the cluster that is in reaches into it.
                    let begun = begins.partition_point(|begin| *begin <= at + place);
                    let begin = begun.checked_sub(1).map_or(from, |of| begins[of]);
                    until = begin.max(from);
                    while out.last().is_some_and(|(_, end)| *end > until) {
                        out.pop();
                    }
                }
            }
        }
        let glyphs = out.into_iter().map(|(glyph, _)| glyph);
        (glyphs.collect(), until, lacks)
    }

    /// Which of the bytes `of` of a text, of the word `word` of it, the run's own font has
    /// nothing to show by, whatever that may gain: clusters, whole, in their order. They
    /// stand at one level, which `turns` them or does not. `by_any` has a mark of a column be
    /// shown by the glyph it has along a line as well.
    pub(super) fn lacks(
        &mut self,
        said: &Said<'_>,
        word: &Range<usize>,
        of: &Range<usize>,
        turns: bool,
        by_any: bool,
    ) -> Vec<Range<usize>> {
        if self.editor.is_none() {
            let mut out = Vec::new();
            let mut at = of.start;
            for shows in self.in_own(said, word, of) {
                let from = at;
                let lacks = match shows {
                    Shows::Glyphs(glyphs) => {
                        at += glyphs.iter().map(|(own, _)| own.text.len()).sum::<usize>();
                        false
                    }
                    Shows::Codes(codes) => {
                        at += codes.iter().map(|(_, says)| says.len()).sum::<usize>();
                        false
                    }
                    Shows::Nothing(c) => {
                        at += c.len_utf8();
                        !marks_nothing(c)
                    }
                };
                if lacks {
                    out.push(from..at);
                }
            }
            return out;
        }
        let mut lacks = Vec::new();
        self.asks = Some(by_any);
        let turns = turns && !self.vertical;
        let asked = self.stretch(said, Some(word), &characters(said, of), turns, &mut lacks);
        self.asks = None;
        match asked {
            Ok(_) => lacks.into_iter().map(|(of, _)| of).collect(),
            Err(_) => vec![of.clone()],
        }
    }

    /// Whether a face at hand draws `text` for what is seen.
    pub(super) fn has_face(&self, text: &str) -> bool {
        let characters: Vec<char> = text.chars().collect();
        let faces = &self.known.faces;
        let face = || faces.drawing(&characters, 0, characters.len(), self.style(), false);
        self.finds.seen && face().is_some()
    }

    /// The glyph of the run's own font for what `characters`, which stand at one
    /// level, begin with, mirrored where the level `turns` them (UAX #9 L4), and
    /// how many of them that is.
    ///
    /// # Errors
    ///
    /// The first of them it cannot show, by its place, and what it lacks for it.
    fn next(
        &mut self,
        characters: &[(usize, char)],
        turns: bool,
    ) -> Result<(SetGlyph, usize), (usize, Lacks)> {
        let is_other = self.worn.is_some();
        let Setter {
            resources,
            name,
            text,
            vertical,
            finds,
            ..
        } = self;
        let first = characters.first().map_or('\0', |(_, c)| *c);
        // Which glyph a character has says nothing where none is seen.
        let seen = finds.seen;
        let leans = |c: char| seen && leans_on_others(c, turns);
        let found = resources.codes(name, |codes| {
            // What draws nothing and has no code goes with the character before it,
            // or the one after where it comes first.
            let silent = |c: char| default_ignorable(c) && !codes.has(c);
            let mut drawn = String::new();
            let mut places: Vec<usize> = Vec::new();
            for (at, (_, c)) in characters.iter().enumerate() {
                if silent(*c) {
                    continue;
                }
                if places.is_empty() && leans(*c) {
                    return Err((at, Lacks::Glyph(*c)));
                }
                if places.len() == LIGATURE || leans(*c) {
                    break;
                }
                let facing = turns.then(|| mirror(*c, Level::RTL)).flatten();
                places.push(at);
                drawn.push(facing.unwrap_or(*c));
            }
            let begin = *places.first().ok_or((0, Lacks::Code(first)))?;
            let code = codes.piece(&drawn, finds, name, resources);
            let code = code.map_err(|lacks| (begin, lacks))?;
            // 9.10.2: a reader guesses what a font of symbols does not say of its codes, which
            // is no reason to have it show a letter of other text.
            if is_other && !codes.states(code.code) {
                return Err((begin, Lacks::Code(first)));
            }
            let last = places.get(code.reads.chars().count().saturating_sub(1));
            let end = last.map_or(begin, |last| *last) + 1;
            let rest = characters.get(end..).unwrap_or_default();
            let after = rest.iter().take_while(|(_, c)| silent(*c)).count();
            Ok((code, end + after))
        });
        let (code, length) = found.unwrap_or(Err((0, Lacks::Code(first))))?;
        let stands = characters.get(..length).unwrap_or_default();
        let glyph = SetGlyph {
            moves: Moves::of(
                resources,
                name,
                code.code,
                code.takes_word_spacing(),
                text.size,
                *vertical,
            ),
            code,
            text: stands.iter().map(|(_, c)| *c).collect(),
            cluster: stands.first().map_or(0, |(at, _)| *at),
            font: None,
            em: 1.0,
            before: 0.0,
            inserted: false,
            apart: false,
            rise: 0.0,
            gained: false,
            stands: None,
            joined: false,
        };
        Ok((glyph, length))
    }

    /// What shows `cluster`, which the run's own font does not as it is typed and
    /// which stands at `at` in `run`, or as many of its first characters as
    /// anything shows together; and how many that is.
    fn elsewhere(
        &mut self,
        run: &[char],
        at: usize,
        cluster: &[(usize, char)],
        turns: bool,
    ) -> (usize, By) {
        if let Some(glyphs) = self.level(run, at, cluster) {
            return (cluster.len(), By::Own(glyphs));
        }
        for length in (1..=cluster.len()).rev() {
            let part = &cluster[..length];
            if length < cluster.len() {
                let (glyphs, shown, _) = self.own(part, 0, &[0], turns);
                if shown == length {
                    return (length, By::Own(glyphs));
                }
            }
            if let Some(glyph) = self.composed(part, turns) {
                return (length, By::Own(vec![glyph]));
            }
            // No face is written for what is not seen, where a name will do.
            if self.finds.seen || self.vertical {
                let faces = &self.known.faces;
                let face = || faces.drawing(run, at, length, self.style(), false);
                if let Some(face) = self.down(run, at, part).or_else(face) {
                    return (length, By::Face(face));
                }
            }
        }
        (cluster.len(), By::Name)
    }

    /// The first face at hand that has a glyph of its own down a column for `cluster`, at
    /// `at` in `run`, where the text goes down one.
    fn down(&self, run: &[char], at: usize, cluster: &[(usize, char)]) -> Option<Rc<Face>> {
        let is_other = |(_, c): &(usize, char)| stands_otherwise(*c);
        let goes_down = self.vertical && cluster.iter().any(is_other);
        let faces = &self.known.faces;
        let face = || faces.drawing(run, at, cluster.len(), self.style(), true);
        goes_down.then(face).flatten()
    }

    /// The glyphs the run's own font has for `cluster`, at `at` in `run` and in a column, as
    /// they are along a line: where it has no others for it there, nor has a face at hand.
    fn level(
        &mut self,
        run: &[char],
        at: usize,
        cluster: &[(usize, char)],
    ) -> Option<Vec<SetGlyph>> {
        let is_other = |(_, c): &(usize, char)| stands_otherwise(*c);
        if !self.vertical || !cluster.iter().any(is_other) {
            return None;
        }
        self.finds.takes_level = true;
        let (glyphs, shown, _) = self.own(cluster, 0, &[0], false);
        self.finds.takes_level = false;
        let is_shown = shown == cluster.len() && self.down(run, at, cluster).is_none();
        is_shown.then_some(glyphs)
    }

    /// The glyph the run's own font has for the one character `cluster` is
    /// equivalent to (UAX #15), where there is one.
    fn composed(&mut self, cluster: &[(usize, char)], turns: bool) -> Option<SetGlyph> {
        let plain: Vec<char> = cluster.iter().map(|(_, c)| *c).collect();
        let composite = canonical_composite(&plain).filter(|_| plain.len() > 1)?;
        let begin = cluster.first()?.0;
        let (glyph, _) = self.next(&[(begin, composite)], turns).ok()?;
        Some(SetGlyph {
            text: plain.into_iter().collect(),
            ..glyph
        })
    }

    /// The first character of `cluster` there is anything of by its name, with what
    /// draws nothing before it and after it, and how many that is.
    fn named(&self, cluster: &[(usize, char)], turns: bool) -> (SetGlyph, usize) {
        let silent = |(_, c): &&(usize, char)| default_ignorable(*c);
        let first = cluster.iter().take_while(silent).count();
        let after = cluster.iter().skip(first + 1).take_while(silent).count();
        let length = (first + 1 + after).min(cluster.len());
        let character = cluster.get(first).map_or('\0', |(_, c)| *c);
        let facing = turns.then(|| mirror(character, Level::RTL)).flatten();
        let next = || self.known.next_object();
        let faces = &self.known.faces;
        let (font, lent) = faces.name(facing.unwrap_or(character), self.style(), next);
        let stands = Stands {
            offset: 0.0,
            advance: lent.width / 1000.0,
        };
        let text = cluster[..length].iter().map(|(_, c)| *c).collect();
        let begin = cluster.first().map_or(0, |(at, _)| *at);
        (self.lent(lent, font, text, begin, stands), length)
    }

    /// A glyph of the font at `font` of those added, which `stands` has in ems of it.
    fn lent(
        &self,
        lent: Lent,
        font: usize,
        text: String,
        cluster: usize,
        stands: Stands,
    ) -> SetGlyph {
        let Stands { offset, advance } = stands;
        let stands = Stands {
            offset: offset * self.em,
            advance: advance * self.em,
        };
        SetGlyph {
            moves: Moves {
                advance: lent.width / 1000.0 * self.size(),
                spaced: lent.code.takes_word_spacing(),
                procedure: false,
            },
            code: lent.code,
            text,
            cluster,
            font: Some(Other::Added(font)),
            em: self.em,
            before: 0.0,
            inserted: false,
            apart: false,
            rise: 0.0,
            gained: false,
            stands: Some(stands),
            joined: false,
        }
    }

    /// Has `out` go on with what the face of `open` shows of `characters`, shaped.
    fn close(
        &self,
        said: &Said<'_>,
        characters: &[(usize, char)],
        open: Option<(Rc<Face>, Range<usize>)>,
        out: &mut Vec<SetGlyph>,
    ) -> Result<(), Lacks> {
        let Some((face, places)) = open else {
            return Ok(());
        };
        let shows = characters.get(places).unwrap_or_default();
        if let (Some((begin, first)), Some((last, c))) = (shows.first(), shows.last()) {
            let glyphs = self.shaped(said, &face, *begin..last + c.len_utf8());
            out.extend(glyphs.ok_or(Lacks::Glyph(*first))?);
        }
        Ok(())
    }

    /// The glyphs of `face` that show the bytes `of` of a text, in the order they
    /// read; `None` where it makes no font of them.
    fn shaped(&self, said: &Said<'_>, face: &Rc<Face>, of: Range<usize>) -> Option<Vec<SetGlyph>> {
        let next = || self.known.next_object();
        let font = self.known.faces.font(face, self.vertical, next)?;
        let sfnt = Sfnt::parse(&face.program)?;
        let shaper = Shaper::new(&sfnt).with_plans(&face.plans);
        let shaper = at_size(shaper, self.size().abs());
        let mut columns = self.vertical.then(|| shaper.column_metrics());
        // 9.7.4.3: every glyph stands upright in a column.
        let orientation = match self.vertical {
            true => Orientation::Upright,
            false => Orientation::Horizontal,
        };
        let mut out = Vec::new();
        for run in said.over(&of) {
            let run = Run { orientation, ..run };
            let shaped = shaper.shape(said.text, &run);
            let em = f64::from(shaped.units_per_em().max(1));
            let ems = |units: i32| f64::from(units) / em;
            let thousandth = |units: i32| (ems(units) * 1000.0).round() as i64;
            let glyphs: Vec<_> = {
                let texts = cluster_texts(said.text, &shaped);
                shaped.glyphs().iter().zip(texts).collect()
            };
            let wanted = glyphs.iter().map(|(glyph, text)| {
                let says = || text.chars().filter(|c| !default_ignorable(*c)).collect();
                Wanted {
                    id: glyph.glyph,
                    says: (!glyph.inserted).then(says),
                    down: columns.as_mut().map(|columns| {
                        let metrics = columns.of(glyph.glyph);
                        let [across, up] = [metrics.origin_x, metrics.origin_y].map(thousandth);
                        [-thousandth(metrics.advance), across, up]
                    }),
                }
            });
            let wanted: Vec<Wanted> = wanted.collect();
            let lent = self.known.faces.lend(font, &wanted)?;
            for ((glyph, text), (wanted, lent)) in glyphs.iter().zip(wanted.iter().zip(lent)) {
                let stands = match wanted.down {
                    None => Stands {
                        offset: ems(glyph.x_offset),
                        advance: ems(glyph.x_advance),
                    },
                    // A reader draws it from its position vector, which the
                    // shaper's offsets count in; and nothing moves it across.
                    Some([_, _, up]) => Stands {
                        offset: -(ems(glyph.y_offset) + up as f64 / 1000.0),
                        advance: -ems(glyph.y_advance),
                    },
                };
                let cluster = usize::try_from(glyph.cluster).unwrap_or_default();
                let mut set = self.lent(lent, font, (*text).to_owned(), cluster, stands);
                set.inserted = glyph.inserted;
                if !self.vertical {
                    set.rise = ems(glyph.y_offset) * self.em;
                }
                out.push(set);
            }
        }
        Some(out)
    }

    /// Has a string begin wherever a code of the run's own font would read
    /// otherwise after the ones before it, as one of a CMap whose codes are of
    /// several lengths may.
    fn part(&self, glyphs: &mut [SetGlyph]) {
        let own = glyphs.iter().enumerate();
        let own = own.filter(|(_, glyph)| glyph.font.is_none() && !glyph.is_gap());
        let own: Vec<usize> = own.map(|(at, _)| at).collect();
        let mut begin = 0;
        while begin < own.len() {
            let codes = own[begin..].iter().map(|at| &glyphs[*at].code);
            let misread = self.resources.codes(self.name, |of| of.misread(codes));
            let Some(wrong) = misread.flatten() else {
                break;
            };
            begin += wrong.max(1);
            if let Some(at) = own.get(begin) {
                glyphs[*at].apart = true;
            }
        }
    }
}

/// How wide a space is in a font that has none, in ems.
pub(super) const SPACE_EMS: f64 = 0.25;

/// What says where a word may be parted at the end of a line, and is seen nowhere else.
pub(super) const SOFT_HYPHEN: char = '\u{AD}';

/// How wide white space is that is not as wide as a font's space.
enum Wide {
    Ems(f64),
    /// As a character is, or as many ems where a font has none for that.
    As(char, f64),
}

/// How wide `c`, which is white space, is where its name says so (The Unicode Standard,
/// 6.2, "Space Characters"); `None` of one that is as wide as a font's space.
fn blank_width(c: char) -> Option<Wide> {
    Some(match c {
        '\u{2000}' | '\u{2002}' => Wide::Ems(0.5),
        '\u{2001}' | '\u{2003}' | '\u{3000}' => Wide::Ems(1.0),
        '\u{2004}' => Wide::Ems(1.0 / 3.0),
        '\u{2005}' => Wide::Ems(0.25),
        '\u{2006}' => Wide::Ems(1.0 / 6.0),
        '\u{2007}' => Wide::As('0', 0.5),
        '\u{2008}' => Wide::As('.', 0.25),
        '\u{2009}' | '\u{202F}' => Wide::Ems(0.2),
        '\u{200A}' => Wide::Ems(0.1),
        '\u{205F}' => Wide::Ems(4.0 / 18.0),
        _ => return None,
    })
}

/// Whether `c` is white space with nothing to see: the ogham space mark is a line.
fn is_blank(c: char) -> bool {
    c.is_whitespace() && c != '\u{1680}'
}

/// The characters of the bytes `of` of the text `said` is of, by where in it each begins.
fn characters(said: &Said<'_>, of: &Range<usize>) -> Vec<(usize, char)> {
    let text = said.text.get(of.clone()).unwrap_or_default();
    let characters = text.char_indices();
    characters.map(|(at, c)| (of.start + at, c)).collect()
}

/// Characters of a text that glyphs of a run's own program show all or none of.
struct Group {
    /// Which they are, by their places among those of the text.
    places: Range<usize>,
    /// The glyphs that draw them, each with where in the text what it stands for
    /// begins; `None` where nothing says which they are.
    glyphs: Option<Vec<(usize, OwnGlyph)>>,
}

/// `clusters`, which draw the characters `places` of `characters`, of `said`, parted
/// wherever `begins` has one begin and no letter joins the next.
fn groups(
    said: &Said<'_>,
    characters: &[(usize, char)],
    begins: &[usize],
    places: Range<usize>,
    clusters: Vec<Cluster>,
) -> Vec<Group> {
    let texts = |from: usize, to: usize| said.text.get(from..to).unwrap_or_default();
    let of = bytes_of(said, characters, &places);
    let mut out = Vec::new();
    let mut begin = places.start;
    let mut open: Option<Vec<(usize, OwnGlyph)>> = Some(Vec::new());
    for cluster in clusters {
        let Range { start, end } = cluster.of;
        open = open.zip(cluster.glyphs).map(|(mut open, glyphs)| {
            match open.last_mut().filter(|_| glyphs.is_empty()) {
                // What draws nothing goes with what comes before it.
                Some((_, before)) => before.text.push_str(texts(start, end)),
                None => open.extend(glyphs.into_iter().map(|glyph| (start, glyph))),
            }
            open
        });
        let place = characters.partition_point(|(at, _)| *at < end);
        let whole = place >= places.end || begins.binary_search(&place).is_ok();
        let from = characters.get(begin).map_or(end, |(at, _)| *at);
        if !whole || join(texts(from, end), texts(end, of.end)) {
            continue;
        }
        out.push(Group {
            places: begin..place,
            glyphs: open.replace(Vec::new()).filter(|glyphs| !glyphs.is_empty()),
        });
        begin = place;
    }
    out
}

/// The bytes of the text `said` is of that `places` of `characters`, which are some of
/// it, are.
fn bytes_of(said: &Said<'_>, characters: &[(usize, char)], places: &Range<usize>) -> Range<usize> {
    let begin = characters
        .get(places.start)
        .map_or(said.text.len(), |(at, _)| *at);
    let last = places
        .end
        .checked_sub(1)
        .and_then(|last| characters.get(last));
    begin..last.map_or(begin, |(at, c)| at + c.len_utf8()).max(begin)
}

/// Gives each of `glyphs`, shown in the state `text`, the number that has it stand
/// where it is to, the pen being where the glyphs before it leave it, and says how
/// far on from there they end, in ems. The number is in thousandths of the size the font
/// it is of is selected at.
///
/// A reader spaces glyphs by `Tc` and `Tw` whatever font they are of (9.3.2,
/// 9.3.3), and moves the pen by the widths a font states, to a thousandth. What a
/// face adds goes on from there, and so does what the run's own program does by its
/// glyphs: nothing parts the glyphs of one character, nor letters that join, and word
/// spacing goes with a space where it does in the run's own font, which `spaces` says,
/// and with no white space that has a width of its own.
fn place(glyphs: &mut [SetGlyph], text: &TextState, vertical: bool, spaces: bool) -> f64 {
    let ems = |along: f64| match text.size == 0.0 {
        true => 0.0,
        false => along / text.size * if vertical { -1.0 } else { 1.0 },
    };
    let (letter, word) = (ems(text.char_spacing), ems(text.word_spacing));
    let parts = |text: &str| matches!(text, " " | "\u{A0}");
    let mut off = 0.0;
    // How far a reader spaces what comes after the last glyph.
    let mut after = 0.0;
    for at in 0..glyphs.len() {
        let next = glyphs.get(at + 1).map(|next| next.font.is_none());
        let glyph = &mut glyphs[at];
        if let Some(gap) = glyph.stands.filter(|_| glyph.is_gap()) {
            let word = if spaces && parts(&glyph.text) {
                word
            } else {
                0.0
            };
            let spacing = next.map_or(after, |_| letter + word);
            off += gap.advance + spacing;
            continue;
        }
        after = letter + if glyph.moves.spaced { word } else { 0.0 };
        let on = off + glyph.stands.map_or(0.0, |stands| stands.offset);
        let number = along(on / glyph.em, vertical);
        glyph.before = if number.is_finite() { number } else { 0.0 };
        off -= glyph.before * glyph.em / if vertical { 1000.0 } else { -1000.0 };
        let own = glyph.font.is_none();
        if own && glyph.stands.is_none() && next.is_none_or(|is_own| is_own) {
            continue;
        }
        let natural = ems(glyph.moves.advance);
        let is_wide = |c: char| blank_width(c).is_some();
        let is_space = match own && glyph.stands.is_some() {
            true => glyph.moves.spaced && !glyph.text.starts_with(is_wide),
            false => parts(&glyph.text) && spaces,
        };
        let spacing = match next {
            None => after,
            Some(_) if glyph.joined => 0.0,
            Some(_) => letter + if is_space { word } else { 0.0 },
        };
        let advance = glyph.stands.map_or(natural, |stands| stands.advance);
        off += advance + spacing - natural - after;
    }
    off
}

/// Has the glyph before each gap in `glyphs`, which go down a column, stand for that as
/// well, or the one after for a gap that is the first: a reader has it by that alone
/// (14.9.4). None does where no glyph says anything.
fn fill(glyphs: &mut [SetGlyph]) {
    let Some(first) = glyphs.iter().position(SetGlyph::says) else {
        return;
    };
    let (mut before, mut last) = (String::new(), None::<usize>);
    for at in 0..glyphs.len() {
        if glyphs[at].is_gap() {
            glyphs[at].code.reads.clear();
            let gap = std::mem::take(&mut glyphs[at].text);
            match last {
                Some(last) => glyphs[last].text.push_str(&gap),
                None => before.push_str(&gap),
            }
        } else if glyphs[at].says() {
            last = Some(at);
        }
    }
    glyphs[first].text.insert_str(0, &before);
}

/// Puts `glyphs`, in the order they read, in the order they are drawn, and marks
/// those nothing parts from the one drawn next.
fn tie(glyphs: &mut [SetGlyph], turns: bool) {
    // The letters before, marks between them passed over.
    let mut before = String::new();
    let mut cluster = None;
    let tied = glyphs.iter().map(|glyph| {
        let marks = glyph.text.chars().next().is_some_and(is_drawn_over);
        let same = cluster == Some(glyph.cluster);
        let tied = cluster.is_some() && (same || marks || join(&before, &glyph.text));
        cluster = Some(glyph.cluster);
        if !marks && !glyph.text.is_empty() {
            before.clone_from(&glyph.text);
        }
        tied
    });
    let mut tied: Vec<bool> = tied.collect();
    if turns {
        glyphs.reverse();
        tied.reverse();
    } else if !tied.is_empty() {
        // Each says it of the one before it.
        tied.rotate_left(1);
    }
    for (glyph, tied) in glyphs.iter_mut().zip(tied) {
        glyph.joined = tied;
    }
}

/// The number of a `TJ` that moves the pen on by `ems` (9.4.3), in the writing
/// mode asked for, to a thousandth of its unit.
pub(super) fn along(ems: f64, vertical: bool) -> f64 {
    // What is subtracted goes back along a line, and down a column.
    let number = if vertical { ems } else { -ems } * 1000.0;
    (number * 1000.0).round() / 1000.0
}

/// The operators that select the fonts glyphs are shown in.
#[derive(Debug, Default)]
pub(super) struct Dress {
    /// What selects each of the others.
    pub(super) fonts: BTreeMap<Other, Vec<u8>>,
    /// What selects the run's own again.
    pub(super) own: Vec<u8>,
}

/// Operators that show text, a `TJ` at a time.
#[derive(Debug, Default)]
pub(super) struct Showing {
    out: Vec<u8>,
    /// What the `TJ` being gathered shows.
    open: Vec<Token>,
    /// Whether a text is being stated.
    is_stating: bool,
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

    /// Shows `glyphs` in the state `text`, which it leaves in force, those that
    /// together read otherwise than the text they stand for in a span that states
    /// it (14.9.4): none where one around them all does.
    pub(super) fn glyphs(&mut self, glyphs: &[SetGlyph], dress: &Dress, text: &TextState) {
        let spans = match self.is_stating {
            true => Vec::new(),
            false => stated(&glyphs.iter().collect::<Vec<_>>()),
        };
        let mut spans = spans.into_iter();
        let mut span = spans.next();
        let mut shown = Vec::new();
        let mut wears = (None, 0.0);
        for (at, glyph) in glyphs.iter().enumerate() {
            let states = span.as_ref().filter(|(places, _)| places.start == at);
            let another = !glyph.is_gap() && (glyph.font.as_ref(), glyph.rise) != wears;
            if states.is_some() || another || glyph.apart || glyph.before != 0.0 {
                self.string(&std::mem::take(&mut shown));
            }
            if let Some((_, states)) = states {
                self.begin_stating(states);
            }
            if another {
                self.wear(&mut wears, (glyph.font.as_ref(), glyph.rise), dress, text);
            }
            if glyph.before != 0.0 {
                self.number(glyph.before);
            }
            shown.extend_from_slice(&glyph.code.bytes);
            if span
                .as_ref()
                .is_some_and(|(places, _)| places.end == at + 1)
            {
                self.string(&std::mem::take(&mut shown));
                self.end_stating();
                span = spans.next();
            }
        }
        self.string(&shown);
        self.wear(&mut wears, (None, 0.0), dress, text);
    }

    /// Has what is shown next be in the font `to` says and as many ems off the
    /// baseline, where what `wears` says is in force.
    fn wear<'g>(
        &mut self,
        wears: &mut (Option<&'g Other>, f64),
        to: (Option<&'g Other>, f64),
        dress: &Dress,
        text: &TextState,
    ) {
        let from = std::mem::replace(wears, to);
        if from == to {
            return;
        }
        self.flush();
        if from.0 != to.0 {
            let selects = to.0.map_or(Some(&dress.own), |font| dress.fonts.get(font));
            self.out
                .extend_from_slice(selects.map_or(&[], Vec::as_slice));
        }
        if from.1 != to.1 {
            let rise = text.rise + to.1 * text.size;
            write_operation(&mut self.out, &[Token::Number(rise)], b"Ts");
        }
    }

    /// Has what is shown next stand in a span that states `text` for it.
    pub(super) fn begin_stating(&mut self, text: &str) {
        self.flush();
        self.is_stating = true;
        let operands = [
            Token::Name(b"Span".to_vec()),
            Token::DictOpen,
            Token::Name(b"ActualText".to_vec()),
            Token::String(text_string(text)),
            Token::DictClose,
        ];
        write_operation(&mut self.out, &operands, b"BDC");
    }

    pub(super) fn end_stating(&mut self) {
        self.flush();
        self.is_stating = false;
        write_operation(&mut self.out, &[], b"EMC");
    }

    /// Has `operators`, which show nothing, run before what is shown next.
    pub(super) fn run(&mut self, operators: &[u8]) {
        if !operators.is_empty() {
            self.flush();
            self.out.extend_from_slice(operators);
        }
    }

    /// Has what is shown next stand at `place`.
    pub(super) fn place(&mut self, place: &Matrix) {
        self.flush();
        write_matrix(&mut self.out, place, b"Tm");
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
    use super::super::gains::Gains;
    use super::super::read;
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::DocumentBuilder;
    use tinker_pdf_content::objects::ObjectKind;

    use BaseDirection::{LeftToRight, RightToLeft};

    /// The characters `/F1` of every page here has a code for, from `a` on,
    /// beside the ones of its base encoding.
    const HAS: [char; 14] = [
        'a', 'b', '\u{301}', '\u{5D0}', '\u{5D1}', '\u{5B8}', '\u{628}', '\u{915}', '\u{94D}',
        '\u{93F}', '\u{1100}', '\u{1161}', '\u{E5}', '\u{AC01}',
    ];

    /// How `text`, of a paragraph that goes `direction`, is set beside a run in that
    /// font, in the state `state` leaves, and the operators that show it so: the
    /// font at `n` of the ones added selected by `/Xn`, and its own again by `/F1`.
    fn set(state: &str, text: &str, direction: BaseDirection) -> (Set, String) {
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
        builder.add_page(100.0, 100.0, |page| {
            page.raw(format!("BT /F1 9 Tf {state} (a) Tj ET").as_bytes());
        });
        let document = authored("a font of a few characters", builder.finish());
        let editor = document.editor();
        let page = read(&editor, 0).expect("the page reads");
        let run = &page.source.read.page.objects[0];
        assert!(matches!(run.kind, ObjectKind::Text(_)));
        let state = &run.state.graphics.text;
        let resources = ReadScope::of_page(&page.source, None);
        let known = Known::of(&editor, &[], Gains::default());
        let setter = Setter::of(&resources, state, false, &[], None, &known);
        let set = setter.expect("the font").set(text, direction);
        let set = set.expect("a line shows any text");
        let mut dress = Dress {
            own: b"/F1 9 Tf\n".to_vec(),
            ..Dress::default()
        };
        for (font, _) in set.fonts() {
            let Other::Added(at) = font else {
                panic!("it is a font of none that was there");
            };
            let selects = format!("/X{at} 9 Tf\n").into_bytes();
            dress.fonts.insert(font.clone(), selects);
        }
        let mut showing = Showing::default();
        showing.glyphs(&set.glyphs, &dress, state);
        let shows = showing.finish();
        (set, shows.iter().map(|byte| char::from(*byte)).collect())
    }

    /// **A character is not shown by its code where the glyph for it is another
    /// beside others**, or stands elsewhere than after them: a letter that joins, a
    /// conjunct, a vowel sign that goes before its consonant, a jamo, and a point in
    /// a line drawn from its end. One that stands after its letter is, and so is
    /// what stands beside one that is not.
    #[test]
    fn what_leans_on_its_neighbours_is_not_shown_by_its_code() {
        for (text, direction, leaning) in [
            ("a\u{628}b", LeftToRight, "\u{628}"),
            ("b\u{915}\u{94D}\u{915}", LeftToRight, "\u{94D}"),
            ("\u{915}\u{93F}a", LeftToRight, "\u{93F}"),
            ("a\u{1100}\u{1161}", LeftToRight, "\u{1100}\u{1161}"),
            ("a\u{5D0}\u{5B8}", RightToLeft, "\u{5B8}"),
            ("a\u{2603}", LeftToRight, "\u{2603}"),
            ("a\u{301}\u{915}", LeftToRight, ""),
        ] {
            let glyphs = set("", text, direction).0.glyphs;
            let own = |c: char| {
                let mut of = glyphs.iter().filter(|glyph| glyph.text.contains(c));
                let glyph = of.next().unwrap_or_else(|| panic!("{text}: {c} is shown"));
                glyph.font.is_none()
            };
            assert!(leaning.chars().all(|c| !own(c)), "{text}");
            let beside = text.chars().filter(|c| matches!(c, 'a' | 'b' | '\u{301}'));
            assert!(beside.into_iter().all(own), "{text}");
        }
    }

    /// A letter and its mark are shown by the code for the two together, where that
    /// is all the font has for them, and a span says which characters they are. So are
    /// the letters of a syllable of Hangul by the code of the syllable.
    #[test]
    fn a_letter_and_its_mark_are_shown_by_one_code() {
        for (whole, code, stated) in [
            ("a\u{30A}", 'm', "\0a\u{3}\n"),
            (
                "\u{1100}\u{1161}\u{11A8}",
                'n',
                "\u{11}\0\u{11}a\u{11}\u{A8}",
            ),
        ] {
            let (set, shows) = set("", &format!("b{whole}b"), LeftToRight);
            let texts: Vec<&str> = set.glyphs.iter().map(|glyph| &*glyph.text).collect();
            assert_eq!(texts, ["b", whole, "b"]);
            assert!(set.glyphs.iter().all(|glyph| glyph.font.is_none()));
            let span = format!("/Span <</ActualText (\u{FE}\u{FF}{stated})>> BDC");
            assert_eq!(shows, format!("(b) Tj\n{span}\n({code}) Tj\nEMC\n(b) Tj"));
        }
    }

    /// What draws nothing and has no code goes along with the character it stands
    /// after, or before where it is the first, and a span says it; and a bracket
    /// that is turned has the code of the one it faces, and a span that says which
    /// it is.
    #[test]
    fn what_the_codes_do_not_say_a_span_does() {
        let says = |text, direction| {
            let (set, shows) = set("", text, direction);
            let texts = set.glyphs.into_iter().map(|glyph| glyph.text);
            (texts.collect::<Vec<_>>(), shows)
        };
        let utf16 = |text: &str| {
            let units = text.encode_utf16().flat_map(u16::to_be_bytes);
            let units: String = units.map(char::from).collect();
            format!("\u{FE}\u{FF}{units}")
                .replace('(', "\\(")
                .replace(')', "\\)")
        };
        let (texts, shows) = says("a\u{200B}b", LeftToRight);
        assert_eq!(texts, ["a\u{200B}", "b"]);
        let span = format!(
            "/Span <</ActualText ({})>> BDC\n(a) Tj\nEMC\n(b) Tj",
            utf16("a\u{200B}")
        );
        assert_eq!(shows, span);
        assert_eq!(says("\u{200B}ab", LeftToRight).0, ["\u{200B}a", "b"]);
        // A mark that says which way what is beside it goes is of the level of
        // neither.
        let marked = says("\u{200E}\u{5D0}\u{200E}\u{5D1}", RightToLeft).0;
        assert_eq!(marked, ["\u{5D1}", "\u{200E}\u{5D0}\u{200E}"]);

        let (texts, shows) = says("(\u{5D0}\u{5D1}", RightToLeft);
        assert_eq!(texts, ["\u{5D1}", "\u{5D0}", "("]);
        assert_eq!(
            shows,
            "(ed) Tj\n/Span <</ActualText (\\()>> BDC\n(\\)) Tj\nEMC"
        );
        assert_eq!(
            says("ab", LeftToRight),
            (vec!["a".to_string(), "b".to_string()], "(ab) Tj".into())
        );
    }

    /// **What is shown in another font leaves the state as it was**: the font is
    /// selected before it and the run's own after it, and so is a rise.
    #[test]
    fn another_font_is_put_on_and_taken_off() {
        // No face draws a character of the last private use area.
        let (with, shows) = set("", "a\u{10FFFD}b", LeftToRight);
        assert_eq!(with.glyphs.len(), 3);
        assert_eq!(shows, "(a) Tj\n/X0 9 Tf\n(!) Tj\n/F1 9 Tf\n(b) Tj");
        let [none] = &with.elsewhere[..] else {
            panic!("one character is not shown in the font");
        };
        assert_eq!((&*none.text, none.face.as_deref()), ("\u{10FFFD}", None));
        let own = |rise| {
            let mut set = set("3 Ts", "ab", LeftToRight).0;
            set.glyphs[0].rise = rise;
            let mut showing = Showing::default();
            let state = TextState {
                size: 10.0,
                rise: 3.0,
                ..TextState::default()
            };
            showing.glyphs(&set.glyphs, &Dress::default(), &state);
            String::from_utf8(showing.finish()).expect("operators")
        };
        assert_eq!(own(0.0), "(ab) Tj");
        assert_eq!(own(0.25), "5.5 Ts\n(a) Tj\n3 Ts\n(b) Tj");
    }

    /// Glyphs stand where their face has them, whatever widths a reader goes on by:
    /// spaced as the run is but for marks and letters that join, and what comes
    /// after them where they end.
    #[test]
    fn a_glyph_stands_where_its_face_has_it() {
        let state = "1.8 Tc 0.9 Tw";
        let (mut set, _) = set(state, "aabb", LeftToRight);
        let text = TextState {
            size: 9.0,
            char_spacing: 1.8,
            word_spacing: 0.9,
            ..TextState::default()
        };
        // As far as the reader has them stand: 0.5 of an em and 0.2 of spacing each.
        let plain = set.length(&text, false);
        assert!((plain - (4.0 * 0.7 - 0.2)).abs() < 1e-9, "{plain}");
        let stands = |offset, advance| Some(Stands { offset, advance });
        // The second a tenth on from where it begins and as wide as it is said to be,
        // the third a mark over it, the fourth narrower than the font says.
        set.glyphs[1].font = Some(Other::Added(0));
        set.glyphs[1].stands = stands(0.1, 0.5);
        set.glyphs[1].joined = true;
        set.glyphs[2].font = Some(Other::Added(0));
        set.glyphs[2].stands = stands(-0.3, 0.0);
        set.glyphs[3].font = Some(Other::Added(0));
        set.glyphs[3].stands = stands(0.0, 0.4);
        let off = place(&mut set.glyphs, &text, false, true);
        let before: Vec<f64> = set.glyphs.iter().map(|glyph| glyph.before).collect();
        // The first leaves the pen at 0.7, the second is drawn at 0.8. The reader is at
        // 1.5 after it, the letter ends at 1.2 and nothing parts the mark, which goes
        // back 0.3 from there: to 0.9. The reader is at 1.6; the last stands at 1.2
        // and the spacing after the mark, 1.4.
        assert_eq!(before, [0.0, -100.0, 600.0, 200.0]);
        // It ends at 1.8, and at 2 with its spacing, where the reader is at 2.1.
        assert!((off + 0.1).abs() < 1e-9, "{off}");
        // In a font selected at ten times the size a thousandth is ten times as much.
        for glyph in &mut set.glyphs[1..] {
            glyph.em = 10.0;
        }
        let off = place(&mut set.glyphs, &text, false, true);
        let before: Vec<f64> = set.glyphs.iter().map(|glyph| glyph.before).collect();
        assert_eq!(before, [0.0, -10.0, 60.0, 20.0]);
        assert!((off + 0.1).abs() < 1e-9, "{off}");
        let places = set.placed(&text, Matrix::IDENTITY, false);
        let at: Vec<f64> = places.iter().map(|at| at.e / 9.0).collect();
        for (at, stands) in at.iter().zip([0.0, 0.8, 0.9, 1.4]) {
            assert!((at - stands).abs() < 1e-9, "{at} for {stands}");
        }
    }
}
