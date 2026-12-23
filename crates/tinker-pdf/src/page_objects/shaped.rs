//! What a paragraph's own fonts show a text by (`docs/design/text-editing.md`, "The
//! font a word is set in"): the run each new character is set as, and the glyphs that
//! run's font has for it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::TextState;
use tinker_pdf_shape::bidi::{self, BaseDirection};

use super::carry::{Known, Stream};
use super::clusters::clusters;
use super::codes::{marks_nothing, ShownBy};
use super::paragraph::Found;
use super::scope::ReadScope;
use super::setting::{Said, Setter, Shows};
use super::text::language_of;
use super::words::{as_one, compared, is_space, Was};
use super::{ObjectId, ObjectKind, PageObjects, Paragraph, ShownGlyph, TextRun};
use crate::{DocumentEditor, FontMetrics, WritingMode};

/// What the fonts of a paragraph show a text by, as [`PageObjects::shaped`] has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Shaped {
    /// The glyphs, in the order the text reads.
    pub glyphs: Vec<ParagraphGlyph>,
    /// The characters none of them shows, each once, in the order the text first has
    /// them. White space is never one: what stands beside it is set apart without a
    /// glyph for it.
    pub missing: Vec<char>,
}

/// A glyph of a font of a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphGlyph {
    /// The run whose font it is of, and whose size and colour it has, by its name on the
    /// page.
    pub object: ObjectId,
    /// Which glyph it is of the program the font embeds, by its number there. `None`
    /// where the font embeds none, or draws by procedures, or where the glyph is the
    /// reader's to choose.
    pub glyph: Option<u16>,
    /// The code that shows it (9.4.3); `None` where the font has none for a glyph that
    /// is in its program.
    pub code: Option<u32>,
    /// What it stands for in the text: nothing where another glyph for the same
    /// characters has it.
    pub text: String,
}

impl PageObjects {
    /// What the fonts of a paragraph, by its place among
    /// [`PageObjects::paragraphs`], show `text` by in its place, and the characters they
    /// do not show; `None` where there is no such paragraph.
    ///
    /// A word the paragraph has already keeps the glyphs it is shown by. Another is
    /// shaped, each of its characters in the font of the one it takes the place of: by
    /// the program the font embeds, or by the one of `faces` that program was cut
    /// from, so that letters join and pairs are kerned as far as the program holds the
    /// glyphs for it; and else by the codes the font says stand for its characters.
    ///
    /// ```
    /// use tinker_pdf::page_objects;
    /// use tinker_pdf::{Document, DocumentBuilder};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_base_font(b"F1", b"Helvetica");
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.text(b"F1", 12.0, 20.0, 60.0, "A line of text");
    /// });
    /// let editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let shaped = page.shaped(0, "A line of \u{3B1}", &[]).expect("the paragraph");
    /// // Helvetica's encoding has no code for a Greek letter.
    /// assert_eq!(shaped.missing, ['\u{3B1}']);
    /// let codes = shaped.glyphs.iter().map(|glyph| glyph.code);
    /// assert!(codes.eq(b"A line of ".map(|code| Some(u32::from(code)))));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn shaped(&self, paragraph: usize, text: &str, faces: &[FontMetrics]) -> Option<Shaped> {
        let (paragraphs, found) = self.found();
        let (paragraph, found) = (paragraphs.get(paragraph)?, found.get(paragraph)?);
        let known = Known::reading(self.source.shared.work(), faces);
        let first = ObjectId::within(&found.path, found.glyphs().next()?.run);
        let names = known.names(&self.source);
        let (streams, _) = Stream::drawing(&self.source, names, &first, &known)?;
        let mut styles = Styles::of(self, paragraph, found, &streams, &known);
        Some(styles.shaped(paragraph, text))
    }
}

/// Which way `text` goes in the place of `paragraph`, whatever lines are ended in it.
pub(super) fn levels(paragraph: &Paragraph, text: &str) -> bidi::Paragraph {
    let direction = match paragraph.rtl {
        true => BaseDirection::RightToLeft,
        false => BaseDirection::LeftToRight,
    };
    bidi::Paragraph::new(&as_one(text), direction)
}

/// The runs of a paragraph, each as the style of what is set anew in it.
pub(super) struct Styles<'s> {
    page: &'s PageObjects,
    found: &'s Found,
    /// The streams that draw them, the one they are written in the last.
    streams: &'s [Stream<'s>],
    vertical: bool,
    known: &'s Known,
    /// What has their fonts, where those can be given something.
    editor: Option<&'s DocumentEditor>,
    /// What sets a text as each does, by its place in the stream.
    setters: BTreeMap<usize, Setter<'s>>,
    /// What all of them that are in a font show, by its name.
    around: BTreeMap<&'s [u8], Rc<ShownBy>>,
}

impl<'s> Styles<'s> {
    pub(super) fn of(
        page: &'s PageObjects,
        paragraph: &Paragraph,
        found: &'s Found,
        streams: &'s [Stream<'s>],
        known: &'s Known,
    ) -> Styles<'s> {
        Styles {
            page,
            found,
            streams,
            vertical: paragraph.wmode == WritingMode::Vertical,
            known,
            editor: None,
            setters: BTreeMap::new(),
            around: BTreeMap::new(),
        }
    }

    /// The same, for an edit of what `editor` has.
    pub(super) fn editing(self, editor: &'s DocumentEditor) -> Styles<'s> {
        Styles {
            editor: Some(editor),
            ..self
        }
    }

    /// What the names of the stream they are written in stand for.
    pub(super) fn names(&self) -> Option<&'s ReadScope<'s>> {
        self.streams.last().map(|stream| &*stream.names)
    }

    /// The run at `index` in the stream, and the state it is shown in.
    pub(super) fn run(&self, index: usize) -> Option<(&'s TextRun, &'s TextState)> {
        let object = self
            .page
            .object(&ObjectId::within(&self.found.path, index))?;
        let ObjectKind::Text(run) = &object.kind else {
            return None;
        };
        let state = &self.streams.last()?.read.objects.get(index)?.state;
        Some((run, &state.graphics.text))
    }

    /// The font of that run, by its name.
    pub(super) fn font(&self, index: usize) -> Option<&'s [u8]> {
        self.run(index)?.1.font.as_deref()
    }

    /// What sets a text as the run at `index` shows its own; `None` where its font is
    /// not among the names.
    pub(super) fn setter(&mut self, index: usize) -> Option<&mut Setter<'s>> {
        if !self.setters.contains_key(&index) {
            let (run, state) = self.run(index)?;
            let names = self.names()?;
            let name = state.font.as_deref()?;
            let around = match self.around.get(name) {
                Some(around) => Rc::clone(around),
                None => {
                    let shown = names.codes(name, |codes| codes.shown(self.shown_in(name)));
                    let shown = Rc::new(shown?);
                    self.around.insert(name, Rc::clone(&shown));
                    shown
                }
            };
            let (known, own) = (self.known, &run.glyphs);
            let streams = self.streams;
            let language = self
                .editor
                .and_then(|editor| language_of(streams, index, editor));
            let setter = Setter::of(names, state, self.vertical, own, language, known)?;
            let setter = setter.among(around);
            let setter = match self.editor {
                Some(editor) => setter.editing(editor),
                None => setter,
            };
            self.setters.insert(index, setter);
        }
        self.setters.get_mut(&index)
    }

    /// The glyphs of the paragraph that are shown in the font `name`.
    fn shown_in(&self, name: &[u8]) -> Vec<&'s ShownGlyph> {
        let mut runs: HashMap<usize, Option<&'s TextRun>> = HashMap::new();
        let glyphs = self.found.glyphs().filter_map(|stood| {
            let run = runs.entry(stood.run).or_insert_with(|| {
                let (run, state) = self.run(stood.run)?;
                (state.font.as_deref() == Some(name)).then_some(run)
            });
            run.as_ref()?.glyphs.get(stood.glyph)
        });
        glyphs.collect()
    }

    /// The bytes `word` of `text` by the runs they are set as, `styled` having for each
    /// of its characters the byte of the one it is set as: characters that are drawn as
    /// one have the style of the first.
    pub(super) fn parts(
        &self,
        text: &str,
        word: &Range<usize>,
        styled: &[usize],
    ) -> Vec<(usize, Range<usize>)> {
        let characters = text.get(word.clone()).unwrap_or_default().char_indices();
        let (places, characters): (Vec<usize>, Vec<char>) = characters.unzip();
        let mut out: Vec<(usize, Range<usize>)> = Vec::new();
        for begin in clusters(&characters).into_iter().rev() {
            let from = word.start + places.get(begin).copied().unwrap_or_default();
            let style = styled.get(begin).and_then(|at| self.found.styled_by(*at));
            let run = style.map_or(0, |stood| stood.run);
            match out.last_mut().filter(|(of, _)| *of == run) {
                Some((_, part)) => part.start = from,
                None => {
                    let end = out.last().map_or(word.end, |(_, part)| part.start);
                    out.push((run, from..end));
                }
            }
        }
        out.reverse();
        out
    }

    /// What shows `text` in the place of `paragraph`, whose runs they are.
    fn shaped(&mut self, paragraph: &Paragraph, text: &str) -> Shaped {
        let levels = levels(paragraph, text);
        let said = Said::of(text, &levels);
        let mut out = Shaped::default();
        // By the run each is of.
        let mut runs: Vec<usize> = Vec::new();
        let mut missing: HashSet<char> = HashSet::new();
        let mut glyph = |run: usize, glyph, code, text: String| {
            runs.push(run);
            out.glyphs.push(ParagraphGlyph {
                object: ObjectId::within(&self.found.path, run),
                glyph,
                code,
                text,
            });
        };
        for word in compared(&paragraph.text, text, |at| self.found.goes_on(at)) {
            let styled = match word.was {
                Was::Same(at) => {
                    for (stood, says) in self.found.draws(at..at + word.of.len()) {
                        let shown = self.run(stood.run);
                        let shown = shown.and_then(|(run, _)| run.glyphs.get(stood.glyph));
                        let code = shown.map(|shown| shown.code);
                        glyph(stood.run, None, code, says.to_owned());
                    }
                    continue;
                }
                Was::Other(styled) => styled,
            };
            let is = text.get(word.of.clone()).unwrap_or_default();
            // What only parts two lines or two words has no glyph.
            let parts =
                |c: char| is_space(c) && (c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
            if is.chars().any(parts) {
                continue;
            }
            for (run, of) in self.parts(text, &word.of, &styled) {
                let setter = self.setter(run);
                let shows = setter.map(|setter| setter.in_own(&said, &word.of, &of));
                for shows in shows.unwrap_or_default() {
                    match shows {
                        Shows::Glyphs(glyphs) => {
                            for (own, code) in glyphs {
                                glyph(run, own.id, code.map(|code| code.code), own.text);
                            }
                        }
                        Shows::Codes(codes) => {
                            for (code, says) in codes {
                                glyph(run, None, Some(code.code), says);
                            }
                        }
                        Shows::Nothing(c) => {
                            if !marks_nothing(c) && missing.insert(c) {
                                out.missing.push(c);
                            }
                        }
                    }
                }
            }
        }
        self.number(&runs, &mut out.glyphs);
        out
    }

    /// Gives each of `glyphs`, which `runs` are of, its number in its font's program,
    /// where only its code is known.
    fn number(&self, runs: &[usize], glyphs: &mut [ParagraphGlyph]) {
        let mut asked: BTreeMap<&[u8], BTreeSet<u32>> = BTreeMap::new();
        let of = |(run, glyph): (&usize, &ParagraphGlyph)| {
            let code = glyph.code.filter(|_| glyph.glyph.is_none())?;
            Some((self.font(*run)?, code))
        };
        for (name, code) in runs.iter().zip(&*glyphs).filter_map(of) {
            asked.entry(name).or_default().insert(code);
        }
        let names = self.names();
        let stated = asked.into_iter().flat_map(|(name, codes)| {
            let stated = names.map(|names| names.stated_glyphs(name, codes));
            let stated = stated.unwrap_or_default().into_iter();
            stated.map(move |(code, glyph)| ((name, code), glyph))
        });
        let stated: HashMap<(&[u8], u32), u16> = stated.collect();
        for (run, glyph) in runs.iter().zip(glyphs) {
            if let Some(of) = of((run, glyph)) {
                glyph.glyph = stated.get(&of).copied();
            }
        }
    }
}
