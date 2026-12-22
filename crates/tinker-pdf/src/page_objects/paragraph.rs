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
use tinker_pdf_layout::uax14::{opportunities, Tailoring};
use tinker_pdf_layout::unicode::{
    is_east_asian, is_extended_pictographic, line_break_class, Class,
};

use super::blocks::{self, Free};
use super::claims::{Claimed, Sequence};
use super::edges::Frame;
use super::read::scope_of;
use super::stretch::{boxes, standing, Reading, Stating, Stretch};
use super::{ObjectId, ObjectKind, ObjectScope, PageObject, PageObjects, RunFont};
use crate::resources::PageResources;
use crate::{Alignment, Quad, WritingMode};

/// A text one box of a page holds the lines of, as [`PageObjects::paragraphs`]
/// finds it.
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

/// The innermost sequence with an `/MCID` each of `scopes` stands in, itself or
/// one around it.
fn sequences(scopes: &[ObjectScope]) -> Vec<Option<Sequence>> {
    let mut out: Vec<Option<Sequence>> = Vec::with_capacity(scopes.len());
    for scope in scopes {
        let own = scope.props.as_ref();
        let own = own.and_then(|props| Some((props.stream, props.mcid?)));
        // A scope opens after the one around it.
        let around = scope.inside.and_then(|around| out.get(around).copied());
        out.push(own.or(around.flatten()));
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
/// them the rest of the text as its lines show it, in the order they are read in.
pub(super) fn paragraphs(page: &PageObjects) -> Vec<Paragraph> {
    let drawings = placed(page);
    let sequences = sequences(page.scopes());
    let of = |object: &PageObject| sequences.get(object.scope?).copied().flatten();
    let runs = || {
        let drawings = drawings.iter().enumerate();
        let objects = drawings.flat_map(|(at, drawing)| {
            let objects = drawing.objects.iter().enumerate();
            objects.map(move |(index, object)| (at, index, object))
        });
        objects.filter(|(_, _, object)| matches!(object.kind, ObjectKind::Text(_)))
    };
    let shown = crate::sort::set(runs().filter_map(|(_, _, object)| of(object)));
    let shared = &page.source.shared;
    let claims = shared.claims();
    let claimed = claims.on(page.index(), &shown);

    // What each holder has of each drawing, and the runs no paragraph has.
    let mut held: BTreeMap<(Whose<'_>, usize), Runs> = BTreeMap::new();
    let mut free = Free::new();
    for (at, index, object) in runs() {
        let claimed = of(object).and_then(|of| claimed.get(&of).copied());
        let Claimed { place, holder } = claimed.unwrap_or_default();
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
    let found = found.into_iter().filter_map(|(holder, at, lines)| {
        let paragraph = paragraph(&lines, drawings.get(at)?, stating.get(at)?, &of)?;
        let element = claims
            .holder(holder)
            .and_then(|holder| holder.element.clone());
        Some(Paragraph {
            element,
            ..paragraph
        })
    });
    found.collect()
}

/// The paragraph `lines` are, drawn by `drawing`; `None` where there are none.
fn paragraph(
    lines: &[Stretch],
    drawing: &Placed<'_>,
    stating: &Stating<'_>,
    sequence: &dyn Fn(&PageObject) -> Option<Sequence>,
) -> Option<Paragraph> {
    let readings = readings(lines, stating);
    let frame = Frame::of(lines, &readings)?;
    let vertical = lines.first()?.baseline.vertical;
    let texts: Vec<String> = readings.iter().map(Reading::text).collect();
    let text = joined(&texts);
    let first_scope = drawing.first_scope();
    let lines = lines.iter().zip(&readings).zip(&frame.lines).zip(texts);
    let lines = lines.map(|(((stretch, reading), edges), text)| ParagraphLine {
        text,
        runs: runs(stretch, reading, drawing, first_scope, sequence),
        area: edges.area(),
    });
    Some(Paragraph {
        text,
        lines: lines.collect(),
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
    })
}

/// What each of `lines` reads as. The text a sequence states for glyphs on
/// several of them, which say something else themselves, is read on the first.
fn readings(lines: &[Stretch], stating: &Stating<'_>) -> Vec<Reading> {
    let none = BTreeMap::new();
    let mut readings: Vec<Reading> = lines.iter().map(|line| line.line(stating, &none)).collect();
    // On which lines each stands, how many glyphs it has there, and what they say.
    let mut across: BTreeMap<usize, (BTreeSet<usize>, usize, String)> = BTreeMap::new();
    for (line, reading) in readings.iter().enumerate() {
        for unit in &reading.units {
            let Some(scope) = unit.stated else {
                continue;
            };
            let (on, glyphs, says) = across.entry(scope).or_default();
            on.insert(line);
            *glyphs += unit.glyphs.len();
            says.push_str(&unit.text);
        }
    }
    let mut given: BTreeMap<usize, BTreeMap<usize, &str>> = BTreeMap::new();
    for (scope, (on, glyphs, says)) in across {
        let stated = stating.holds(scope);
        let stated = stated.filter(|(_, all, text)| *all == glyphs && !same_words(text, &says));
        let (Some((_, _, text)), 2..) = (stated, on.len()) else {
            continue;
        };
        for (place, line) in on.into_iter().enumerate() {
            let text = if place == 0 { text } else { "" };
            given.entry(line).or_default().insert(scope, text);
        }
    }
    for (line, given) in given {
        if let (Some(stretch), Some(reading)) = (lines.get(line), readings.get_mut(line)) {
            *reading = stretch.line(stating, &given);
        }
    }
    readings
}

/// Whether two texts are the same but for white space and the hyphens a word is
/// parted by at the end of a line.
fn same_words(a: &str, b: &str) -> bool {
    fn words(text: &str) -> impl Iterator<Item = char> + '_ {
        let parts = |c: &char| !c.is_whitespace() && !matches!(c, '-' | '\u{AD}' | '\u{2010}');
        text.chars().filter(parts)
    }
    words(a).eq(words(b))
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
    let mut space = "";
    for unit in &reading.units {
        if unit.glyphs.is_empty() {
            space = " ";
            continue;
        }
        let mut text = &*unit.text;
        for glyph in stretch.glyphs.get(unit.glyphs.clone()).unwrap_or_default() {
            let own = (glyph.run, unit.stated);
            match parts.last_mut().filter(|part| part.of == own) {
                Some(part) => part.glyphs.push((glyph.glyph, [space, text].concat())),
                None => parts.push(Part {
                    of: own,
                    glyphs: vec![(glyph.glyph, text.to_owned())],
                }),
            }
            (text, space) = ("", "");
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

/// The text `lines` are read as together.
fn joined(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        if out.is_empty() || line.is_empty() {
            out.push_str(line);
            continue;
        }
        match hyphen_join(&out, Some(line)) {
            Some(join) => {
                out.truncate(out.trim_end().len());
                if join == HyphenJoin::Hard {
                    out.pop();
                    out.push('\u{AD}');
                }
                out.push_str(line.trim_start());
            }
            None => {
                if parted(&out, line) {
                    out.push(' ');
                }
                out.push_str(line);
            }
        }
    }
    out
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
pub(super) fn ideographic(c: char) -> bool {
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
            assert_eq!(joined(&lines), together, "{above:?} {below:?}");
        }
        let lines = ["a line", "", "of nothing", "and on"].map(str::to_owned);
        assert_eq!(joined(&lines), "a line of nothing and on");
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
