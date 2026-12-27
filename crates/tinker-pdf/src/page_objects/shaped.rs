//! What a paragraph's own fonts show a text by (`docs/design/text-editing.md`, "The
//! font a word is set in"): the run each new character is set as, and the glyphs that
//! run's font has for it.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::{TextRenderMode, TextState};

use super::carry::{Known, Stream};
use super::clusters::{clusters, join};
use super::codes::{marks_nothing, ShownBy};
use super::compared::Compared;
use super::paragraph::Found;
use super::scope::ReadScope;
use super::setting::{Said, Setter, Shows, SOFT_HYPHEN};
use super::text::language_of;
use super::words::{is_space, Was};
use super::{ObjectId, ObjectKind, PageObjects, Paragraph, ShownGlyph, TextRun};
use crate::{DocumentEditor, FontMetrics, WritingMode};

/// What the fonts of a paragraph show a text by, as [`PageObjects::shaped`] has it.
///
/// Which letters of a word a paragraph's own fonts do not have, before the word is put there:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphGlyph, Shaped};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let word: Shaped = page.shaped(0, "ABBA", &[]).ok_or("there is no such paragraph")?;
/// assert_eq!(word.missing, ['B']);
/// let first: &ParagraphGlyph = word.glyphs.first().ok_or("it has none of them")?;
/// assert_eq!((first.text.as_str(), &first.object), ("A", &0.into()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Shaped {
    /// The glyphs, in the order the text reads.
    pub glyphs: Vec<ParagraphGlyph>,
    /// The characters neither the font of their run shows nor another of the paragraph that
    /// is as heavy and as slanted, each once, in the order the text first has them. White
    /// space is never one: what stands beside it is set apart without a glyph for it.
    pub missing: Vec<char>,
}

/// A glyph of a font of a paragraph.
///
/// The signs of its font that a paragraph would show a word by, for a program that draws the
/// word itself before it is put there:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphGlyph};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A A"));
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let word = page.shaped(0, "AA A", &[]).ok_or("there is no such paragraph")?;
/// let sign = |glyph: &ParagraphGlyph| glyph.glyph.is_some();
/// assert!(word.glyphs.iter().all(sign) && word.missing.is_empty());
/// assert_eq!(word.glyphs.iter().map(|glyph| glyph.text.as_str()).collect::<String>(), "AA A");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphGlyph {
    /// The run whose font it is of, by its name on the page.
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
    /// glyphs for it; and else by the codes the font says stand for its characters. What
    /// that font does not show another one of the paragraph does that is as heavy and as
    /// slanted.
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

/// How many fonts of a paragraph are asked for what the one of a run does not show.
const FONTS: usize = 16;

/// A font of a paragraph, and which of the runs in it are to be seen and which are not.
struct FontOf<'s> {
    name: &'s [u8],
    seen: BTreeSet<usize>,
    unseen: BTreeSet<usize>,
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
    /// What sets a text as each does, by its place in the stream, in its own font or in the
    /// one of `fonts` at a place.
    setters: BTreeMap<(usize, Option<usize>), Setter<'s>>,
    /// What all of them that are in a font show, by its name.
    around: BTreeMap<&'s [u8], Rc<ShownBy>>,
    /// The first fonts of the paragraph.
    fonts: OnceCell<Vec<FontOf<'s>>>,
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
            fonts: OnceCell::new(),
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
        self.setter_in(index, None)
    }

    /// The same, in the font of the paragraph at `font` where there is one.
    pub(super) fn setter_in(
        &mut self,
        index: usize,
        font: Option<usize>,
    ) -> Option<&mut Setter<'s>> {
        let of = (index, font);
        if self.setters.contains_key(&of) {
            return self.setters.get_mut(&of);
        }
        let setter = if let Some(font) = font {
            let name = self.fonts().get(font)?.name;
            let around = self.around(name)?;
            self.setter(index)?.beside(name)?.among(around)
        } else {
            let (run, state) = self.run(index)?;
            let names = self.names()?;
            let name = state.font.as_deref()?;
            let around = self.around(name)?;
            let (known, own) = (self.known, &run.glyphs);
            let streams = self.streams;
            let language = self
                .editor
                .and_then(|editor| language_of(streams, index, editor));
            let setter = Setter::of(names, state, self.vertical, own, language, known)?;
            let setter = setter.among(around);
            match self.editor {
                Some(editor) => setter.editing(editor),
                None => setter,
            }
        };
        self.setters.insert(of, setter);
        self.setters.get_mut(&of)
    }

    /// What the glyphs of the paragraph say that are shown in the font `name`.
    fn around(&mut self, name: &'s [u8]) -> Option<Rc<ShownBy>> {
        if let Some(around) = self.around.get(name) {
            return Some(Rc::clone(around));
        }
        let names = self.names()?;
        let shown = names.codes(name, |codes| codes.shown(self.shown_in(name)))?;
        let shown = Rc::new(shown);
        self.around.insert(name, Rc::clone(&shown));
        Some(shown)
    }

    /// The first fonts of the paragraph, in the order it is drawn.
    fn fonts(&self) -> &[FontOf<'s>] {
        self.fonts.get_or_init(|| {
            let mut fonts: Vec<FontOf<'s>> = Vec::new();
            for run in crate::sort::set(self.found.glyphs().map(|glyph| glyph.run)) {
                let Some((_, state)) = self.run(run) else {
                    continue;
                };
                let Some(name) = state.font.as_deref() else {
                    continue;
                };
                if fonts.iter().all(|font| font.name != name) && fonts.len() < FONTS {
                    fonts.push(FontOf {
                        name,
                        seen: BTreeSet::new(),
                        unseen: BTreeSet::new(),
                    });
                }
                let Some(font) = fonts.iter_mut().find(|font| font.name == name) else {
                    continue;
                };
                let runs = match state.render_mode {
                    TextRenderMode::Invisible => &mut font.unseen,
                    _ => &mut font.seen,
                };
                runs.insert(run);
            }
            fonts
        })
    }

    /// The run nearest to the one at `run` that shows something in the font at `font`, to be
    /// seen or not as that does.
    fn nearest(&self, run: usize, font: usize) -> Option<usize> {
        let of = self.fonts().get(font)?;
        let (_, state) = self.run(run)?;
        let runs = match state.render_mode {
            TextRenderMode::Invisible => &of.unseen,
            _ => &of.seen,
        };
        let before = runs.range(..run).next_back();
        let after = runs.range(run..).next();
        let both = before.into_iter().chain(after).copied();
        both.min_by_key(|own| own.abs_diff(run))
    }

    /// The other fonts of the paragraph that may show what the one of the run at `run` does
    /// not, the nearest first: those that are as heavy and as slanted, and those that are not.
    fn others(&mut self, run: usize) -> [Vec<usize>; 2] {
        let own = self.font(run);
        let looks = self.setter(run).map(|setter| setter.looks());
        let fonts = self.fonts().iter().enumerate();
        let others = fonts.filter(|(_, font)| Some(font.name) != own);
        let others = others.filter_map(|(at, _)| Some((self.nearest(run, at)?.abs_diff(run), at)));
        let mut others: Vec<(usize, usize)> = others.collect();
        crate::sort::ascending(&mut others);
        let mut out = [Vec::new(), Vec::new()];
        for (_, font) in others {
            let setter = self.setter_in(run, Some(font));
            let alike = setter.map(|setter| !setter.is_seen() || Some(setter.looks()) == looks);
            if let Some(alike) = alike {
                out[usize::from(!alike)].push(font);
            }
        }
        out
    }

    /// The bytes `of` of a text, of the word `word` of it, by the font each is to be shown in
    /// where the run at `run` shows them: `None` for its own, and else one of the paragraph's.
    /// They stand at one level, which `turns` them or does not.
    ///
    /// What the run's font shows is shown by it. What it does not another font of the
    /// paragraph does that is as heavy and as slanted, before any face is asked; or, in an
    /// edit, after them one that is not. What is drawn as one is shown in one font.
    pub(super) fn shown_by(
        &mut self,
        said: &Said<'_>,
        run: usize,
        word: &Range<usize>,
        of: &Range<usize>,
        turns: bool,
    ) -> Vec<(Option<usize>, Range<usize>)> {
        let own = vec![(None, of.clone())];
        if self.fonts().len() < 2 {
            return own;
        }
        let lacks = |styles: &mut Styles<'s>, font: Option<usize>, by_any: bool| {
            let setter = styles.setter_in(run, font);
            setter.map(|setter| setter.lacks(said, word, of, turns, by_any))
        };
        match lacks(&mut *self, None, false) {
            Some(lacks) if !lacks.is_empty() => {}
            _ => return own,
        }
        let [alike, mut others] = self.others(run);
        if self.editor.is_none() {
            others.clear();
        }
        if alike.is_empty() && others.is_empty() {
            return own;
        }
        // Which fonts, in their order, and whether faces are asked before them.
        let mut asked: Vec<(Option<usize>, bool, bool)> = Vec::new();
        for (fonts, after) in [(alike, false), (others, true)] {
            let own = std::iter::once(None).filter(|_| !after);
            let fonts: Vec<Option<usize>> = own.chain(fonts.into_iter().map(Some)).collect();
            // A mark of a column is shown as it stands there by any of them first.
            for by_any in [false, true] {
                if !by_any || self.vertical {
                    asked.extend(fonts.iter().map(|font| (*font, by_any, after)));
                }
            }
        }
        let mut known: Vec<Option<Vec<Range<usize>>>> = vec![None; asked.len()];
        let mut out: Vec<(Option<usize>, Range<usize>)> = Vec::new();
        for unit in units(said.text, of) {
            let mut font = None;
            for (at, (by, by_any, after)) in asked.iter().enumerate() {
                let known = &mut known[at];
                if known.is_none() {
                    let lacks = lacks(&mut *self, *by, *by_any);
                    *known = Some(lacks.unwrap_or_else(|| vec![of.clone()]));
                }
                let lacks = known.as_deref().unwrap_or_default();
                let next = lacks.partition_point(|lacks| lacks.end <= unit.start);
                if lacks.get(next).is_none_or(|lacks| lacks.start >= unit.end) {
                    let says = said.text.get(unit.clone()).unwrap_or_default();
                    let is_lent = *after && self.is_lent(run, says);
                    font = by.filter(|_| !is_lent);
                    break;
                }
            }
            match out.last_mut().filter(|(by, _)| *by == font) {
                Some((_, part)) => part.end = unit.end,
                None => out.push((font, unit)),
            }
        }
        out
    }

    /// Whether a face at hand draws `text` where the run at `run` shows it, to be seen.
    fn is_lent(&mut self, run: usize, text: &str) -> bool {
        self.setter(run).is_some_and(|setter| setter.has_face(text))
    }

    /// The font the hyphen is shown in that a line ends in where the run at `run` shows it, as
    /// [`Styles::shown_by`] says of a text.
    pub(super) fn hyphen_in(&mut self, run: usize) -> Option<usize> {
        let has = |styles: &mut Styles<'s>, font: Option<usize>| {
            let setter = styles.setter_in(run, font);
            setter.is_some_and(|setter| setter.wide(&[SOFT_HYPHEN, '-']).is_some())
        };
        if has(&mut *self, None) {
            return None;
        }
        let [alike, others] = self.others(run);
        let alike = alike.into_iter().find(|font| has(&mut *self, Some(*font)));
        if alike.is_some() || self.is_lent(run, "-") {
            return alike;
        }
        others.into_iter().find(|font| has(&mut *self, Some(*font)))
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
        let compared = Compared::of(self.page, paragraph, self.found, text);
        let goes = compared.goes();
        let said = Said::of(text, &goes);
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
        for word in compared.words {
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
            let parts = self.parts(text, &word.of, &styled).into_iter();
            let parts = parts.flat_map(|(run, of)| {
                let by = self.shown_by(&said, run, &word.of, &of, false).into_iter();
                by.map(move |(font, of)| (run, font, of))
            });
            let parts: Vec<(usize, Option<usize>, Range<usize>)> = parts.collect();
            for (run, font, of) in parts {
                let setter = self.setter_in(run, font);
                let shows = setter.map(|setter| setter.in_own(&said, &word.of, &of));
                let run = font.and_then(|font| self.nearest(run, font)).unwrap_or(run);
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

/// The bytes `of` of `text` by what is drawn as one of them: clusters, and letters that join.
fn units(text: &str, of: &Range<usize>) -> Vec<Range<usize>> {
    let characters = text.get(of.clone()).unwrap_or_default().char_indices();
    let (places, characters): (Vec<usize>, Vec<char>) = characters.unzip();
    let begins = clusters(&characters).into_iter();
    let begins = begins.map(|begin| of.start + places.get(begin).copied().unwrap_or_default());
    let begins: Vec<usize> = begins.collect();
    let ends = begins.iter().skip(1).copied().chain([of.end]);
    let texts = |from: usize, to: usize| text.get(from..to).unwrap_or_default();
    let mut out: Vec<Range<usize>> = Vec::new();
    for (from, to) in begins.iter().copied().zip(ends) {
        let last = out.last_mut();
        match last.filter(|last| join(texts(last.start, from), texts(from, to))) {
            Some(last) => last.end = to,
            None => out.push(from..to),
        }
    }
    out
}
