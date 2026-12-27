//! A page's text as paragraphs: the runs one element of the structure tree
//! claims, or the lines one block of the page has where none does, put on the lines
//! they are drawn on and read as one text (`docs/design/text-editing.md`, "What a
//! paragraph is").

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::objects::{ObjectKind as Drawn, StreamObjects};
use tinker_pdf_content::plain::{hyphen_join, HyphenJoin};
use tinker_pdf_cos::ObjRef;
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_unicode::uax14::{opportunities, Tailoring};
use tinker_pdf_unicode::unicode::{
    is_east_asian, is_extended_pictographic, line_break_class, Class,
};

use super::blocks::{self, Free};
use super::claims::{Claimed, Sequence, Shown};
use super::edges::Frame;
use super::read::scope_of;
use super::readings::readings;
use super::setting::SOFT_HYPHEN;
use super::statements::Parts;
use super::stretch::{boxes, standing, turns, Reading, Stating, Stood, Stretch, Unit};
use super::{ObjectId, ObjectKind, PageObject, PageObjects, RunFont};
use crate::resources::PageResources;
use crate::{Alignment, Quad, WritingMode};

/// A text one box of a page holds the lines of, as [`PageObjects::paragraphs`]
/// finds it.
///
/// How the paragraphs of a page are set, for a program that is to set more like them:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, Paragraph};
/// use tinker_pdf::Alignment;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.text(b"F", 12.0, 20.0, 60.0, "A paragraph drawn on two");
/// #     page.text(b"F", 12.0, 20.0, 46.0, "lines of the page.");
/// # });
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let first: &Paragraph = page.paragraphs().first().ok_or("it has no text")?;
/// assert_eq!((first.lines.len(), first.leading), (2, 14.0));
/// assert_eq!((first.alignment, first.rtl), (Alignment::Left, false));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Paragraph {
    /// What it reads as, in logical order: its lines, each joined to the next by
    /// what the break between them stood for. That is a space, or nothing where
    /// one of the two has it already, in a script that sets none between words, and
    /// after a dash. A word a hyphen parts is whole again, with a soft hyphen
    /// (U+00AD) where it was parted.
    pub text: String,
    /// Its lines, from the top down, or from the right of a text that goes down
    /// columns.
    pub lines: Vec<ParagraphLine>,
    /// The element of the structure tree whose text it is; `None` of text none
    /// claims.
    pub element: Option<ParagraphElement>,
    /// The box its lines stand in, in the page's default user space: along them from
    /// the least place one begins at to the greatest one ends at, and across them from
    /// an em box over the first baseline to one under the last
    /// ([`ShownGlyph::quad`](super::ShownGlyph::quad)).
    pub area: Quad,
    /// From one baseline to the next, by the middle one of the steps between them; of
    /// one line alone, 1.2 of an em.
    pub leading: f64,
    /// How far apart two words stand in a line that nothing stretches: the last of a
    /// justified paragraph. `None` where no two words stand in a line.
    pub word_spacing: Option<f64>,
    /// How its lines are set between the sides of the box, `Left` the side their
    /// baselines run from: the top of a column. What one line alone does not tell is
    /// the side it reads from.
    pub alignment: Alignment,
    /// Whether it reads from right to left.
    pub rtl: bool,
    /// Whether its lines go across the page or down it, as its fonts write.
    pub wmode: WritingMode,
}

/// The element of the structure tree (14.7.2) a [`Paragraph`] is of.
///
/// The headings of a page, by what its document says that each paragraph is:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphElement};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.tagged(b"H1", |page| page.text(b"F", 14.0, 20.0, 70.0, "Tides"));
/// #     page.tagged(b"P", |page| page.text(b"F", 12.0, 20.0, 40.0, "High water at noon"));
/// # });
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let is_heading = |element: &ParagraphElement| element.standard_type.starts_with('H');
/// let headings =
///     page.paragraphs().iter().filter(|one| one.element.as_ref().is_some_and(is_heading));
/// assert_eq!(headings.map(|one| one.text.as_str()).collect::<Vec<_>>(), ["Tides"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphElement {
    /// Its own object; `None` for one written inside another.
    pub reference: Option<ObjRef>,
    /// Its `/S` as the file has it.
    pub raw_type: String,
    /// The standard type that is, by the role map (14.7.3).
    pub standard_type: String,
}

/// One line of a [`Paragraph`]: what stands along one baseline.
///
/// Which lines of a paragraph leave more than a third of its width empty:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphLine};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.text(b"F", 12.0, 20.0, 60.0, "A paragraph drawn on two");
/// #     page.text(b"F", 12.0, 20.0, 46.0, "lines.");
/// # });
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let paragraph = page.paragraphs().first().ok_or("it has no text")?;
/// let width = |line: &ParagraphLine| line.area.lr.0 - line.area.ll.0;
/// let whole = paragraph.area.lr.0 - paragraph.area.ll.0;
/// let short = paragraph.lines.iter().filter(|line| width(line) < whole * 2.0 / 3.0);
/// assert_eq!(short.map(|line| line.text.trim_end()).collect::<Vec<_>>(), ["lines."]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ParagraphLine {
    /// What it reads as, in logical order, a space where its glyphs stand apart.
    pub text: String,
    /// What shows it, in the order it reads.
    pub runs: Vec<ParagraphRun>,
    /// Its em box, in the page's default user space, the white space that ends it not
    /// counted.
    pub area: Quad,
}

/// What one run shows of a [`ParagraphLine`], as far as nothing else is read in
/// between.
///
/// The words of a paragraph that are in bold:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphRun};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_base_font(b"B", b"Helvetica-Bold");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"BT /F 12 Tf 20 60 Td (High water at ) Tj /B 12 Tf (noon) Tj ET");
/// # });
/// # let editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let is_bold =
///     |run: &&ParagraphRun| run.font.base_font.as_ref().is_some_and(|name| name.contains("Bold"));
/// let runs = page.paragraphs().iter().flat_map(|one| &one.lines).flat_map(|line| &line.runs);
/// assert_eq!(runs.filter(is_bold).map(|run| run.text.as_str()).collect::<Vec<_>>(), ["noon"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ParagraphRun {
    /// The run, by its name on the page.
    pub object: ObjectId,
    /// Which of its glyphs ([`TextRun::glyphs`](super::TextRun::glyphs)).
    pub glyphs: Range<usize>,
    /// What they read as in the line. Of several runs that a sequence states one
    /// text for the first has it all.
    pub text: String,
    /// The font they are shown in.
    pub font: RunFont,
    /// Its size, `Tf`'s ([`TextRun::size`](super::TextRun::size)).
    pub size: f64,
    /// The marked-content identifier of the innermost sequence that has one
    /// (14.7.4.2): what the structure tree claims them by.
    pub mcid: Option<u32>,
    /// The sequence that states what they read as (14.9.4), by its index in
    /// [`PageObjects::scopes`].
    pub stated: Option<usize>,
}

/// What a [`Paragraph`] was read from.
pub(super) struct Found {
    /// The forms it is drawn inside, outermost first.
    pub(super) path: Vec<usize>,
    /// How it is set.
    pub(super) frame: Frame,
    /// Its lines, each with what it reads as.
    pub(super) lines: Vec<(Stretch, Reading)>,
    /// Where each character of its text begins, and which unit of which line it is of:
    /// none for the space a break between two lines stood for.
    pub(super) characters: Vec<(usize, Option<(usize, usize)>)>,
    /// What its runs are claimed by.
    pub(super) sequences: BTreeSet<Option<Sequence>>,
}

impl Found {
    fn of(
        path: &[usize],
        frame: Frame,
        lines: Vec<(Stretch, Reading)>,
        (text, of): (&str, Vec<Origin>),
        sequences: BTreeSet<Option<Sequence>>,
    ) -> Found {
        // The unit each character of a line is of.
        let units = lines.iter().map(|(_, reading)| {
            let units = reading.units.iter().enumerate();
            let of = units.flat_map(|(unit, of)| of.text.chars().map(move |_| unit));
            of.collect()
        });
        let units: Vec<Vec<usize>> = units.collect();
        let characters = text.char_indices().zip(of).map(|((at, _), of)| {
            let unit = of.and_then(|(line, place)| Some((line, *units.get(line)?.get(place)?)));
            (at, unit)
        });
        Found {
            path: path.to_vec(),
            characters: characters.collect(),
            frame,
            lines,
            sequences,
        }
    }

    /// Which way the elements over it say it goes, those over all of it alike; `page` is
    /// what it was found on.
    pub(super) fn declared(&self, page: &PageObjects) -> Option<BaseDirection> {
        let sequences: Option<BTreeSet<Sequence>> = self.sequences.iter().copied().collect();
        let sequences = sequences?;
        let source = &page.source;
        let says = source.shared.directions(source.page.reference, &sequences);
        let mut says = sequences.iter().map(|sequence| says.get(sequence));
        let first = says.next()?;
        says.all(|other| other == first).then_some(*first?)
    }

    pub(super) fn unit(&self, (line, unit): (usize, usize)) -> Option<(&Stretch, &Unit)> {
        let (stretch, reading) = self.lines.get(line)?;
        Some((stretch, reading.units.get(unit)?))
    }

    /// The characters of its text that begin in its bytes `of`.
    pub(super) fn within(&self, of: Range<usize>) -> Range<usize> {
        let place = |at: usize| self.characters.partition_point(|(byte, _)| *byte < at);
        place(of.start)..place(of.end)
    }

    /// Whether what draws the character at the byte `at` of its text draws the one
    /// before it as well.
    pub(super) fn goes_on(&self, at: usize) -> bool {
        let place = self.within(at..at).start;
        let of = |place: usize| self.characters.get(place).and_then(|(_, of)| *of);
        let before = place.checked_sub(1).and_then(of);
        before.is_some() && before == of(place)
    }

    /// The glyphs that draw the bytes `of` of its text, in the order they read, each
    /// with what is read by it: all of what draws the last character, and nothing of
    /// what draws the one before the first. What reads as nothing goes with what is
    /// read before it, or at the very beginning after it.
    pub(super) fn draws(&self, of: Range<usize>) -> Vec<(&Stood, &str)> {
        let within = self.within(of.clone());
        let characters = self.characters.get(within.clone()).unwrap_or_default();
        let mut units: Vec<(usize, usize)> = characters.iter().filter_map(|(_, of)| *of).collect();
        units.dedup();
        let silent = |at: &(usize, usize)| {
            let unit = self.unit(*at);
            unit.is_some_and(|(_, unit)| unit.text.is_empty())
        };
        let mut out = Vec::new();
        if within.start == 0 {
            out.extend(self.units_from((0, 0)).take_while(silent));
        }
        for at in units.into_iter().skip(usize::from(self.goes_on(of.start))) {
            out.push(at);
            out.extend(self.units_from(at).skip(1).take_while(silent));
        }
        let glyphs = out.into_iter().filter_map(|at| self.unit(at));
        let glyphs = glyphs.flat_map(|(stretch, unit)| {
            let texts = std::iter::once(&*unit.text).chain(std::iter::repeat(""));
            stretch.reads(unit).into_iter().zip(texts)
        });
        glyphs.collect()
    }

    /// What the bytes `of` of its text, `text`, are by the runs that show them: each unit by
    /// the run of its first glyph, as it reads there, so that a hyphen a word is parted by at
    /// the end of a line is one, with a soft one after it. What is stated and no glyph shows
    /// is by the one that shows what the sequence has before it, or after it where that is
    /// the first.
    pub(super) fn says(&self, text: &str, of: Range<usize>) -> Parts {
        /// The run, the sequence that states it, and what it is.
        type Part<'u> = (Option<usize>, Option<usize>, &'u str);
        let mut parts: Vec<Part<'_>> = Vec::new();
        let mut last = None;
        for (at, own) in self.characters.get(self.within(of)).unwrap_or_default() {
            let shown = own.and_then(|own| self.unit(own));
            let glyphs = shown.map(|(stretch, unit)| stretch.glyphs.get(unit.glyphs.clone()));
            let run = glyphs
                .flatten()
                .and_then(|glyphs| Some(glyphs.first()?.run));
            match shown {
                Some((_, unit)) if last != *own => parts.push((run, unit.stated, &unit.text)),
                Some(_) => {}
                None => parts.push((None, None, " ")),
            }
            if text
                .get(*at..)
                .is_some_and(|rest| rest.starts_with(SOFT_HYPHEN))
            {
                parts.push((run, None, "\u{AD}"));
            }
            last = *own;
        }

        let beside = |parts: &mut dyn Iterator<Item = &mut Part<'_>>| {
            let mut before = None;
            for (run, stated, _) in parts.filter(|(_, stated, _)| stated.is_some()) {
                match run {
                    Some(_) => before = Some((*run, *stated)),
                    None => {
                        *run = before
                            .filter(|(_, of)| of == stated)
                            .and_then(|(run, _)| run)
                    }
                }
            }
        };
        beside(&mut parts.iter_mut());
        beside(&mut parts.iter_mut().rev());
        let mut out = Parts::default();
        for (run, _, text) in parts {
            out.add(run, text);
        }
        out
    }

    /// Every unit from the one at `at` on, by its line and its place there.
    fn units_from(
        &self,
        (line, unit): (usize, usize),
    ) -> impl Iterator<Item = (usize, usize)> + '_ {
        let lines = self.lines.iter().enumerate().skip(line);
        lines.flat_map(move |(at, (_, reading))| {
            let begin = if at == line { unit } else { 0 };
            (begin..reading.units.len()).map(move |unit| (at, unit))
        })
    }

    /// The glyph whose style the character at the byte `at` of its text has: the one
    /// that draws it, or for one nothing draws the one before it, or else the first of
    /// all.
    pub(super) fn styled_by(&self, at: usize) -> Option<&Stood> {
        let drawn = |(_, of): &(usize, Option<(usize, usize)>)| {
            let (stretch, unit) = self.unit((*of)?)?;
            stretch.letter(unit)
        };
        let end = self.within(at..at + 1).end;
        let before = self.characters.get(..end).unwrap_or_default();
        let first = || self.lines.iter().find_map(|(line, _)| line.glyphs.first());
        before.iter().rev().find_map(drawn).or_else(first)
    }

    /// Every glyph of it.
    pub(super) fn glyphs(&self) -> impl Iterator<Item = &Stood> {
        self.lines.iter().flat_map(|(line, _)| &line.glyphs)
    }
}

/// One drawing of a stream: the page's content, or a form's.
pub(super) struct Placed<'p> {
    /// The forms it is drawn inside, outermost first, itself the last.
    path: Vec<usize>,
    pub(super) read: &'p StreamObjects,
    /// The same as the page has them.
    pub(super) objects: &'p [PageObject],
    pub(super) names: Arc<PageResources>,
}

impl Placed<'_> {
    /// Which of the page's scopes the first of this stream's is.
    fn first_scope(&self) -> usize {
        let mut pairs = self.objects.iter().zip(&self.read.objects);
        pairs
            .find_map(|(object, read)| object.scope?.checked_sub(read.scope?))
            .unwrap_or(0)
    }
}

/// Every drawing of a stream on `page`, one before those inside it.
fn placed(page: &PageObjects) -> Vec<Placed<'_>> {
    let source = &page.source;
    let work = source.shared.work();
    let mut out = vec![Placed {
        path: Vec::new(),
        read: &source.read.page,
        objects: page.objects(),
        names: scope_of(&source.shared, &source.page, work),
    }];
    let mut at = 0;
    while let Some(around) = out.get(at) {
        let mut inside = Vec::new();
        for (index, (object, read)) in around.objects.iter().zip(&around.read.objects).enumerate() {
            let (ObjectKind::Form { children, .. }, Drawn::Form(form)) = (&object.kind, &read.kind)
            else {
                continue;
            };
            let Some(content) = form.content.as_deref() else {
                continue;
            };
            let own = around.names.form_resources(&form.invoked.name);
            inside.push(Placed {
                path: [&around.path[..], &[index]].concat(),
                read: content,
                objects: children,
                names: own.unwrap_or_else(|| Arc::clone(&around.names)),
            });
        }
        out.append(&mut inside);
        at += 1;
    }
    out
}

/// Runs of one drawing of a stream one holder claims, each by which claim of the
/// page's it is claimed by and its place in the stream.
type Runs = BTreeSet<(usize, usize)>;

/// What a run is of: the holder that claims it, and the layer that hides it, since what
/// is seen and what is not are never one text.
pub(super) type Whose<'p> = (usize, Option<&'p str>);

/// The paragraphs of `page`: those of the structure tree in its order, and after
/// them the rest of the text as its lines show it, in the order they are read in. Each
/// with what it was read from.
pub(super) fn paragraphs(page: &PageObjects) -> (Vec<Paragraph>, Vec<Found>) {
    let drawings = placed(page);
    let shown = Shown::on(page);
    let of = |object: &PageObject| shown.around(object);
    let runs = || {
        let drawings = drawings.iter().enumerate();
        let objects = drawings.flat_map(|(at, drawing)| {
            let objects = drawing.objects.iter().enumerate();
            objects.map(move |(index, object)| (at, index, object))
        });
        objects.filter(|(_, _, object)| matches!(object.kind, ObjectKind::Text(_)))
    };
    let shared = &page.source.shared;
    let claims = page.source.claims();
    let sequences = shown.all();
    let claimed = claims.on(page.index(), &sequences);

    // What each holder has of each drawing, and the runs no paragraph has.
    let mut held: BTreeMap<(Whose<'_>, usize), Runs> = BTreeMap::new();
    let mut free = Free::new();
    for (at, index, object) in runs() {
        let claimed = of(object).and_then(|of| claimed.get(&of).copied());
        let Claimed { place, holder, .. } = claimed.unwrap_or_default();
        let whose = (holder, object.hidden_by.as_deref());
        match claims
            .holder(holder)
            .is_some_and(|holder| holder.is_paragraph)
        {
            true => {
                held.entry((whose, at)).or_default().insert((place, index));
            }
            false => {
                free.insert((at, index), whose);
            }
        }
    }
    let mut order: Vec<((Whose<'_>, usize), Runs)> = held.into_iter().collect();
    crate::sort::by_key(&mut order, |((_, drawing), runs)| {
        (runs.first().map(|(place, _)| *place), *drawing)
    });

    // What states a text in each of them.
    let stating: Vec<Stating<'_>> = drawings
        .iter()
        .map(|drawing| Stating::of(drawing.read))
        .collect();
    let mut found = Vec::new();
    for (((holder, _), at), runs) in order {
        let Some(drawing) = drawings.get(at) else {
            continue;
        };
        let glyphs = runs.iter().filter_map(|(_, index)| {
            let object = drawing.read.objects.get(*index)?;
            let to_the_page = &object.state.graphics.ctm;
            standing(object, *index, &drawing.names, to_the_page)
        });
        let boxes = boxes(glyphs.flatten()).into_iter();
        found.extend(boxes.map(|lines| (holder, at, lines)));
    }
    if !free.is_empty() {
        let blocks = shared.blocks(&page.source.page);
        found.append(&mut blocks::paragraphs(&blocks, &drawings, &free, &stating));
    }
    // Which way the document says its text goes, where any of it may go from the right.
    let turned = runs().any(|(_, _, object)| match &object.kind {
        ObjectKind::Text(run) => run.text.chars().any(turns),
        _ => false,
    });
    let declared = turned.then(|| shared.directions(page.source.page.reference, &sequences));
    let declared = declared.unwrap_or_default();
    let goes = |object: &PageObject| declared.get(&of(object)?).copied();
    let found = found.into_iter().filter_map(|(holder, at, lines)| {
        let says = Says {
            sequence: &of,
            goes: &goes,
        };
        let (paragraph, found) = paragraph(lines, drawings.get(at)?, stating.get(at)?, &says)?;
        let element = claims
            .holder(holder)
            .and_then(|holder| holder.element.clone());
        let paragraph = Paragraph {
            element,
            ..paragraph
        };
        Some((paragraph, found))
    });
    found.unzip()
}

/// What the structure of the document says of a run.
struct Says<'p> {
    /// The marked content it is claimed by.
    sequence: &'p dyn Fn(&PageObject) -> Option<Sequence>,
    /// Which way the elements over it say it goes.
    goes: &'p dyn Fn(&PageObject) -> Option<BaseDirection>,
}

/// The paragraph `lines` are, drawn by `drawing`; `None` where there are none.
fn paragraph(
    lines: Vec<Stretch>,
    drawing: &Placed<'_>,
    stating: &Stating<'_>,
    says: &Says<'_>,
) -> Option<(Paragraph, Found)> {
    let Says { sequence, goes } = says;
    // Of runs that say it all alike, that way.
    let shown = lines.iter().flat_map(|line| &line.glyphs);
    let shown = crate::sort::set(shown.map(|glyph| glyph.run));
    let sequences = shown.iter().map(|run| sequence(drawing.objects.get(*run)?));
    let sequences = crate::sort::set(sequences);
    let mut declared = shown.iter().map(|run| goes(drawing.objects.get(*run)?));
    let first = declared.next().flatten();
    let declared = first.filter(|first| declared.all(|other| other == Some(*first)));
    let (frame, readings) = readings(&lines, stating, &drawing.names, declared)?;
    let vertical = lines.first()?.baseline.vertical;
    let texts: Vec<String> = readings.iter().map(Reading::text).collect();
    let (text, of) = joined(&texts);
    let first_scope = drawing.first_scope();
    let shown = lines.iter().zip(&readings).zip(&frame.lines).zip(texts);
    let shown = shown.map(|(((stretch, reading), edges), text)| ParagraphLine {
        text,
        runs: runs(stretch, reading, drawing, first_scope, sequence),
        area: edges.area(),
    });
    let shown = shown.collect();
    let lines = lines.into_iter().zip(readings).collect();
    let paragraph = Paragraph {
        text,
        lines: shown,
        element: None,
        area: frame.area()?,
        leading: frame.leading,
        word_spacing: frame.space,
        alignment: frame.alignment,
        rtl: frame.rtl,
        wmode: match vertical {
            true => WritingMode::Vertical,
            false => WritingMode::Horizontal,
        },
    };
    let text = (&*paragraph.text, of);
    let found = Found::of(&drawing.path, frame, lines, text, sequences);
    Some((paragraph, found))
}

/// The runs that show `stretch`, of `drawing`, which reads as `reading`.
/// `first_scope` is the first of the page's scopes that is of that drawing, and
/// `sequence` what an object is claimed by.
fn runs(
    stretch: &Stretch,
    reading: &Reading,
    drawing: &Placed<'_>,
    first_scope: usize,
    sequence: &dyn Fn(&PageObject) -> Option<Sequence>,
) -> Vec<ParagraphRun> {
    // What each run has of the line before another is read: its glyphs, each with
    // what is read by it.
    let mut parts: Vec<Part> = Vec::new();
    let mut space = String::new();
    for unit in &reading.units {
        if unit.glyphs.is_empty() {
            space.push_str(&unit.text);
            continue;
        }
        let mut text = &*unit.text;
        for glyph in stretch.glyphs.get(unit.glyphs.clone()).unwrap_or_default() {
            let own = (glyph.run, unit.stated);
            match parts.last_mut().filter(|part| part.of == own) {
                Some(part) => part.glyphs.push((glyph.glyph, [&*space, text].concat())),
                None => parts.push(Part {
                    of: own,
                    glyphs: vec![(glyph.glyph, text.to_owned())],
                }),
            }
            text = "";
            space.clear();
        }
    }
    let mut out = Vec::new();
    for part in parts {
        let (index, stated) = part.of;
        let Some(object) = drawing.objects.get(index) else {
            continue;
        };
        let ObjectKind::Text(run) = &object.kind else {
            continue;
        };
        out.extend(
            part.in_ranges()
                .into_iter()
                .map(|(glyphs, text)| ParagraphRun {
                    object: ObjectId::within(&drawing.path, index),
                    glyphs,
                    text,
                    font: run.font.clone(),
                    size: run.size,
                    mcid: sequence(object).map(|(_, mcid)| mcid),
                    stated: stated.map(|scope| first_scope + scope),
                }),
        );
    }
    out
}

/// Glyphs of one run read one after another.
struct Part {
    /// The run, and the sequence that states what they read as.
    of: (usize, Option<usize>),
    /// Each with what it is read as.
    glyphs: Vec<(usize, String)>,
}

impl Part {
    /// Its glyphs by the ranges of the run's they are, with what each range reads
    /// as: one, whichever way the text goes, unless another run shows something
    /// among them.
    fn in_ranges(self) -> Vec<(Range<usize>, String)> {
        let places = || self.glyphs.iter().map(|(glyph, _)| *glyph);
        let first = places().min().unwrap_or(0);
        let end = places().max().map_or(0, |last| last + 1);
        if end - first == self.glyphs.len() {
            let text = self.glyphs.into_iter().map(|(_, text)| text).collect();
            return vec![(first..end, text)];
        }
        let mut out: Vec<(Range<usize>, String)> = Vec::new();
        for (glyph, text) in self.glyphs {
            let beside = |range: &Range<usize>| range.end == glyph || glyph + 1 == range.start;
            match out.last_mut().filter(|(range, _)| beside(range)) {
                Some((range, says)) => {
                    *range = range.start.min(glyph)..range.end.max(glyph + 1);
                    says.push_str(&text);
                }
                None => out.push((glyph..glyph + 1, text)),
            }
        }
        out
    }
}

/// How much of a line is looked at for whether another may follow it without a
/// space: what UAX #14 looks back through is a few characters.
const JOINT_CONTEXT: usize = 16;

/// Which line a character of a text is of, and its place among those of that; none for
/// the space the break between two lines stood for.
pub(super) type Origin = Option<(usize, usize)>;

/// The text `lines` are read as together, a soft hyphen in it where a break put one.
pub(crate) fn together(lines: &[String]) -> String {
    joined(lines).0
}

/// The text `lines` are read as together, and which of their characters each of its
/// own is.
pub(super) fn joined(lines: &[String]) -> (String, Vec<Origin>) {
    let mut out = String::new();
    let mut of: Vec<Origin> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let mut says = &**line;
        let mut first = 0;
        if !out.is_empty() && !line.is_empty() {
            match hyphen_join(&out, Some(line)) {
                Some(join) => {
                    let end = out.trim_end().len();
                    let white = out.get(end..).unwrap_or_default().chars().count();
                    out.truncate(end);
                    of.truncate(of.len().saturating_sub(white));
                    if join == HyphenJoin::Hard {
                        // In the hyphen's place.
                        out.pop();
                        out.push('\u{AD}');
                    }
                    says = line.trim_start();
                    let white = line.get(..line.len() - says.len());
                    first = white.unwrap_or_default().chars().count();
                }
                None if parted(&out, line) => {
                    out.push(' ');
                    of.push(None);
                }
                None => {}
            }
        }
        out.push_str(says);
        of.extend(
            (first..)
                .zip(says.chars())
                .map(|(place, _)| Some((at, place))),
        );
    }
    (out, of)
}

/// Whether the line break class of `c` is one of `classes`.
fn is_of(c: char, classes: &[Class]) -> bool {
    classes.contains(&line_break_class(c))
}

/// Whether `c` is Hangul, which may break between any two syllables, and has spaces
/// between words.
fn hangul(c: char) -> bool {
    is_of(c, &[Class::H2, Class::H3, Class::JL, Class::JV, Class::JT])
}

/// Whether `c` is of a script that has no spaces between words and breaks beside
/// any letter.
pub(crate) fn ideographic(c: char) -> bool {
    is_east_asian(c) && !is_extended_pictographic(c) && !hangul(c)
}

/// Whether the break between a line that ends as `above` does and one that begins
/// as `below` stood for a space neither of the two has.
fn parted(above: &str, below: &str) -> bool {
    let mut ends = above.chars().rev();
    let (Some(last), Some(first)) = (ends.next(), below.chars().next()) else {
        return false;
    };
    if last.is_whitespace() || first.is_whitespace() {
        return false;
    }
    // After a dash or a slash the line was free to end, unless the space before it
    // says that one stood after it too.
    if matches!(last, '-' | '/' | '\u{2010}'..='\u{2015}') {
        return ends.next().is_some_and(char::is_whitespace);
    }
    let unspaced = ideographic(last) || ideographic(first) || (hangul(last) && hangul(first));
    // Thai and its like break between words, by a dictionary, and set no space there.
    if is_of(last, &[Class::SA]) && is_of(first, &[Class::SA]) {
        return false;
    }
    !(unspaced && may_break(above, below))
}

/// Whether a line may end between `above` and `below` as they stand (UAX #14).
fn may_break(above: &str, below: &str) -> bool {
    let from = above.char_indices().rev().take(JOINT_CONTEXT).last();
    let head = above.get(from.map_or(0, |(at, _)| at)..).unwrap_or(above);
    let near: String = head
        .chars()
        .chain(below.chars().take(JOINT_CONTEXT))
        .collect();
    let mut breaks = opportunities(&near, Tailoring::UAX14).into_iter();
    breaks.any(|opportunity| opportunity.at == head.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a break between two lines stood for, in the scripts that set a space
    /// between words and in those that set none.
    #[test]
    fn a_break_stands_for_what_its_script_sets() {
        for (above, below, together) in [
            ("two", "words", "two words"),
            ("a space ", "drawn", "a space drawn"),
            ("one", "\u{3000}wide", "one\u{3000}wide"),
            ("", "alone", "alone"),
            // Marks a line may end after have a space after them all the same.
            ("Stop!", "Go", "Stop! Go"),
            ("100%", "of", "100% of"),
            ("\u{201C}quoted\u{201D}", "so", "\u{201C}quoted\u{201D} so"),
            ("fine \u{1F642}", "thanks", "fine \u{1F642} thanks"),
            // Hyphens and dashes.
            ("hyphen-", "ation", "hyphen\u{AD}ation"),
            ("hyphen- ", " ation", "hyphen\u{AD}ation"),
            ("hyphen\u{2010}", "ation", "hyphen\u{AD}ation"),
            ("soft\u{AD}", "Hyphen", "soft\u{AD}Hyphen"),
            ("Anglo-", "Saxon", "Anglo-Saxon"),
            ("one\u{2014}", "two", "one\u{2014}two"),
            ("one \u{2013}", "two", "one \u{2013} two"),
            ("either/", "or", "either/or"),
            // Ideographs and kana, with one another and with Latin.
            ("\u{4F7F}\u{7528}", "\u{8005}", "\u{4F7F}\u{7528}\u{8005}"),
            ("\u{6771}\u{4EAC}", "\u{306B}", "\u{6771}\u{4EAC}\u{306B}"),
            ("\u{4F7F}\u{7528}", "PDF", "\u{4F7F}\u{7528}PDF"),
            ("\u{7528}\u{FF0C}", "\u{4F7F}", "\u{7528}\u{FF0C}\u{4F7F}"),
            ("\u{300D}\u{201D}", "\u{4F7F}", "\u{300D}\u{201D}\u{4F7F}"),
            // Hangul inside a word, and beside Latin.
            ("\u{D55C}\u{AD6D}", "\u{C5B4}", "\u{D55C}\u{AD6D}\u{C5B4}"),
            ("\u{D55C}\u{AD6D}", "PDF", "\u{D55C}\u{AD6D} PDF"),
            // Thai.
            (
                "\u{E20}\u{E32}\u{E29}\u{E32}",
                "\u{E44}",
                "\u{E20}\u{E32}\u{E29}\u{E32}\u{E44}",
            ),
            ("\u{E20}\u{E32}", "PDF", "\u{E20}\u{E32} PDF"),
        ] {
            let lines = [above, below].map(str::to_owned);
            let (text, of) = joined(&lines);
            assert_eq!(text, together, "{above:?} {below:?}");
            // Each character is the one of the lines it is said to be, but for the
            // hyphen a soft one is in the place of.
            assert_eq!(text.chars().count(), of.len(), "{above:?} {below:?}");
            for (c, of) in text.chars().zip(of) {
                let was = of.map(|(line, place)| lines[line].chars().nth(place));
                match was.map(|was| was.expect("a character of the line")) {
                    Some(was) if was == c => {}
                    Some(hyphen) => assert!(c == '\u{AD}' && matches!(hyphen, '-' | '\u{2010}')),
                    None => assert_eq!(c, ' '),
                }
            }
        }
        let lines = ["a line", "", "of nothing", "and on"].map(str::to_owned);
        assert_eq!(joined(&lines).0, "a line of nothing and on");
    }

    /// Glyphs of one run read one after another are one range of its glyphs whichever
    /// way they read, and more only where another run shows something among them.
    #[test]
    fn a_run_is_named_by_its_ranges() {
        let ranges = |glyphs: &[usize]| {
            let glyphs = glyphs.iter().map(|at| (*at, at.to_string())).collect();
            let of = (0, None);
            Part { of, glyphs }.in_ranges()
        };
        let one = |range, text: &str| vec![(range, text.to_owned())];
        assert_eq!(ranges(&[3, 4, 5]), one(3..6, "345"));
        assert_eq!(ranges(&[5, 4, 3]), one(3..6, "543"));
        // Latin, Hebrew with its points, and Latin again.
        assert_eq!(ranges(&[0, 1, 6, 7, 4, 5, 2, 3, 8]), one(0..9, "016745238"));
        assert_eq!(
            ranges(&[0, 1, 5, 4]),
            [(0..2, "01".to_owned()), (4..6, "54".to_owned())]
        );
        assert_eq!(ranges(&[]), one(0..0, ""));
    }
}
