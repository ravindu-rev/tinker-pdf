//! Placeholders: texts found on a page as it reads, across the runs that show
//! them, and values shown in their place (`docs/design/page-objects.md`, "Text
//! found on a line").

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::objects::ObjectKind as Drawn;
use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use super::carry::{Known, Stream};
use super::cuts::{Cut, Value};
use super::faces::FaceWarning;
use super::plan::{Plan, Plans};
use super::scope::ReadScope;
use super::sequence::Stated;
use super::stretch::{stretches, Reading, Stating, Stood, Stretch, Unit};
use super::write::applied;
use super::{Applied, EditError, ObjectId, PageObjects};
use crate::{DocumentEditor, FontMetrics};

/// A text a page shows, and what [`replace_placeholders`] shows in its place.
///
/// ```
/// use tinker_pdf::page_objects::Placeholder;
///
/// let name = Placeholder::new("{{name}}", "Ada Lovelace");
/// assert_eq!(name.find, "{{name}}");
///
/// use tinker_pdf::page_objects::PlaceholderAlign;
///
/// let total = Placeholder::new("{{total}}", "99.00").aligned(PlaceholderAlign::Right);
/// assert_eq!(total.align, PlaceholderAlign::Right);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Placeholder {
    /// The text as the page reads, whatever marks it as a placeholder among it.
    /// White space in it stands for white space of any kind and any width.
    pub find: String,
    /// The text shown instead, on one line: a line break or a tab in it is a
    /// space. None at all leaves the place empty.
    pub value: String,
    /// Where the value stands in the place of the text.
    pub align: PlaceholderAlign,
}

impl Placeholder {
    /// `value` wherever the page shows `find`, begun where that begins.
    #[must_use]
    pub fn new(find: impl Into<String>, value: impl Into<String>) -> Placeholder {
        Placeholder {
            find: find.into(),
            value: value.into(),
            align: PlaceholderAlign::default(),
        }
    }

    /// The same, the value standing as `align` has it.
    #[must_use]
    pub fn aligned(mut self, align: PlaceholderAlign) -> Placeholder {
        self.align = align;
        self
    }
}

/// Where a value stands in the room its [`Placeholder`] took up along its line,
/// from the first glyph of it to the last. A value wider than that goes over on
/// the side it is not held to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlaceholderAlign {
    /// Where the line begins to be read: at the left of the room, at the right of
    /// it on a line that reads from the right, and at the top of it in a column.
    #[default]
    Start,
    /// Against the left of the room, or the top of it in a column.
    Left,
    /// In the middle of the room.
    Center,
    /// Against the right of the room, or the foot of it in a column.
    Right,
}

impl PlaceholderAlign {
    /// How much of what a value leaves of its room stands before it, on a line
    /// that reads `direction`.
    fn before(self, direction: BaseDirection) -> f64 {
        match self {
            PlaceholderAlign::Center => 0.5,
            PlaceholderAlign::Right => 1.0,
            PlaceholderAlign::Start if direction == BaseDirection::RightToLeft => 1.0,
            PlaceholderAlign::Start | PlaceholderAlign::Left => 0.0,
        }
    }
}

/// What [`replace_placeholders`] replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Replaced {
    /// What was written.
    pub applied: Applied,
    /// Every place a placeholder was found, in the order the page draws them.
    pub places: Vec<PlaceholderPlace>,
    /// What of the values is not shown in the font of its run, in the order the
    /// page draws it.
    pub warnings: Vec<FaceWarning>,
}

/// Where a placeholder was found.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlaceholderPlace {
    /// Which one, by its index in the list.
    pub placeholder: usize,
    /// The run its value is shown by, as the page was read: the one that showed
    /// the first of its characters.
    pub object: ObjectId,
}

impl Replaced {
    /// How often the placeholder at `index` of the list was found.
    #[must_use]
    pub fn count(&self, index: usize) -> usize {
        let places = self.places.iter();
        places.filter(|place| place.placeholder == index).count()
    }
}

/// Shows the value of each of `placeholders` wherever the page `page` was read
/// from shows the text it stands for, in the font and the style of the run that
/// shows the first character of it.
///
/// A character that font has no code or no glyph for is shown in the first of
/// `faces` that draws it, one as heavy and as upright as the run first, or in one
/// the build carries, which is then embedded with the glyphs shown and named by the
/// resources of what shows them. Where no face draws it, it is there to be read in a
/// standard font a reader draws what it has for. [`Replaced::warnings`] says of
/// each such stretch which it was.
///
/// A placeholder is found as the page reads, along one line: across the runs that
/// show parts of it, in a form the page draws, and where a sequence states a
/// replacement text (14.9.4) by that text, which then states the value. Where two
/// placeholders begin at one place the longer is found. The value stands where
/// the placeholder began, or as [`Placeholder::align`] has it in the room the
/// placeholder took up, and everything else on the line stays where it was,
/// however wide the value is.
///
/// The whole list applies or none of it does, as [`apply`](super::apply)'s: what
/// is written is what changed, a form other placements draw is copied for this
/// one, and the page is read again to edit it again.
///
/// ```
/// use tinker_pdf::page_objects::{self, Placeholder};
/// use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F1", b"Helvetica");
/// builder.add_page(200.0, 100.0, |page| {
///     page.raw(b"BT /F1 12 Tf 20 50 Td (Dear {{na) Tj (me}},) Tj ET");
/// });
/// let mut editor = Document::open(builder.finish())?.editor();
///
/// let page = page_objects::read(&editor, 0)?;
/// let name = Placeholder::new("{{name}}", "Ada");
/// let replaced = page_objects::replace_placeholders(&mut editor, &page, &[name], &[])?;
/// assert_eq!(replaced.count(0), 1);
/// assert!(replaced.warnings.is_empty());
///
/// let saved = Document::open(editor.save(&WriteOptions::default()))?;
/// let text = saved.page(0).unwrap().text().plain_text();
/// assert!(text.contains("Dear Ada"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`EditError`], naming what is refused: as [`apply`](super::apply)'s for a page
/// that is no longer what was read, and [`EditError::NoCode`] or
/// [`EditError::NoGlyph`] for a character of a value in a column that neither the
/// run's font nor any face at hand shows: a standard font goes down none (9.7.4.3).
pub fn replace_placeholders(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    placeholders: &[Placeholder],
    faces: &[FontMetrics],
) -> Result<Replaced, EditError> {
    let (applied, warnings, places) = applied(editor, page, faces, |known, _| {
        let mut finding = Finding::of(placeholders);
        let names = Rc::new(ReadScope::of_page(&page.source, known.work()));
        let content = Stream::of_page(&page.source, names);
        finding.stream(&content, known, &[], &[]);
        Ok(finding.planned())
    })?;
    Ok(Replaced {
        applied,
        places,
        warnings,
    })
}

/// A sequence that states a text, by the stream it stands in and its place among
/// the scopes there.
type Sequence = (Vec<usize>, usize);

/// What the values put in a sequence come to for the text it states.
struct Restating {
    /// An object in it.
    object: usize,
    /// The text it states now.
    was: String,
    /// What it reads as with them, where one stretch is all that stands in it.
    reads: Option<String>,
    /// The placeholders found in it, in their order; `None` where one is only
    /// partly in it.
    found: Option<Vec<usize>>,
}

/// What one stretch has in a sequence something of was taken from.
#[derive(Default)]
struct Touched {
    /// How many glyphs, and what they read as with what stands there instead.
    glyphs: usize,
    reads: String,
    /// The placeholders found in it, and whether one is only partly in it.
    found: Vec<usize>,
    partly: bool,
}

/// A sequence a form stands in that states a text for what the form draws.
#[derive(Clone)]
struct Around<'s> {
    sequence: Sequence,
    /// The form.
    object: usize,
    states: &'s str,
}

/// Placeholders being looked for.
struct Finding<'f> {
    placeholders: &'f [Placeholder],
    /// The text of each, white space as one space.
    wanted: Vec<Vec<char>>,
    /// Those that begin with a character, the longest first.
    begins: HashMap<char, Vec<usize>>,
    plans: Plans<'static>,
    places: Vec<PlaceholderPlace>,
    stated: BTreeMap<Sequence, Restating>,
}

/// A character of a reading.
struct Letter {
    character: char,
    /// The unit it is of.
    unit: usize,
    /// Where in that unit's text it is.
    at: usize,
}

/// Units of a reading a text takes the place of.
struct Taken {
    units: Range<usize>,
    /// Up to which letter of the reading it goes.
    letters: usize,
    text: String,
    /// The placeholders among them.
    placeholders: Vec<usize>,
}

impl<'f> Finding<'f> {
    fn of(placeholders: &'f [Placeholder]) -> Finding<'f> {
        let mut wanted = Vec::with_capacity(placeholders.len());
        let mut begins: HashMap<char, Vec<usize>> = HashMap::new();
        for (index, placeholder) in placeholders.iter().enumerate() {
            let mut text: Vec<char> = Vec::new();
            for character in placeholder.find.chars().map(spaced) {
                if character != ' ' || text.last() != Some(&' ') {
                    text.push(character);
                }
            }
            if let Some(first) = text.first() {
                begins.entry(*first).or_default().push(index);
            }
            wanted.push(text);
        }
        for places in begins.values_mut() {
            crate::sort::by_key(places, |index| Reverse(wanted[*index].len()));
        }
        Finding {
            placeholders,
            wanted,
            begins,
            plans: Plans::new(),
            places: Vec::new(),
            stated: BTreeMap::new(),
        }
    }

    /// Finds what `stream`, drawn at `path`, shows of the placeholders, and what
    /// the forms it draws do.
    fn stream<'s>(
        &mut self,
        stream: &Stream<'s>,
        known: &Known,
        path: &[usize],
        around: &[Around<'s>],
    ) {
        let read = stream.read;
        let stating = Stating::of(read);
        for stretch in stretches(stream) {
            self.stretch(&stretch, &stating, path, around);
        }
        if let Some(plan) = self.plans.get_mut(path) {
            settled(plan, stream, &stating);
        }
        for (index, object) in read.objects.iter().enumerate() {
            let Some(within) = stream.within(object, known) else {
                continue;
            };
            let states = stating.around(index);
            let states = states.and_then(|scope| Some((scope, stating.text(scope)?)));
            let here = states.map(|(scope, states)| Around {
                sequence: (path.to_vec(), scope),
                object: index,
                states,
            });
            let around = around.iter().chain(&here).cloned().collect::<Vec<_>>();
            self.stream(&within, known, &[path, &[index]].concat(), &around);
        }
    }

    fn stretch(
        &mut self,
        stretch: &Stretch,
        stating: &Stating<'_>,
        path: &[usize],
        around: &[Around<'_>],
    ) {
        let reading = stretch.reading(stating);
        let taken = self.taken(&reading);
        for taken in &taken {
            let Some(home) = self.replace(stretch, &reading, taken, path) else {
                continue;
            };
            let object = ObjectId::within(path, home.run);
            let places = taken.placeholders.iter().map(|index| PlaceholderPlace {
                placeholder: *index,
                object: object.clone(),
            });
            self.places.extend(places);
            for around in around {
                let stated = self.stated(around.sequence.clone(), around.object, around.states);
                if let Some(found) = &mut stated.found {
                    found.extend(&taken.placeholders);
                }
            }
        }
        if !taken.is_empty() {
            self.restate(&reading, &taken, stating, path);
        }
    }

    /// What of `reading` is taken, in the order it reads.
    fn taken(&self, reading: &Reading) -> Vec<Taken> {
        let units = reading.units.iter().enumerate();
        let letters = units.flat_map(|(unit, read)| {
            let characters = read.text.char_indices();
            characters.map(move |(at, character)| Letter {
                character: spaced(character),
                unit,
                at,
            })
        });
        let letters: Vec<Letter> = letters.collect();
        let mut out: Vec<Taken> = Vec::new();
        let mut at = 0;
        while let Some(letter) = letters.get(at) {
            let begin = self.begins.get(&letter.character).into_iter().flatten();
            let found = begin.copied().find_map(|index| {
                let end = ends(&self.wanted[index], &letters, &reading.units, at)?;
                Some((index, end))
            });
            let Some((index, end)) = found else {
                at += 1;
                continue;
            };
            let value = one_line(&self.placeholders[index].value);
            let last = letters[end - 1].unit;
            let said = |letter: &Letter| &reading.units[letter.unit].text[letter.at..];
            // Two in one unit, which goes whole, take it together.
            match out.last_mut().filter(|taken| taken.units.end > letter.unit) {
                Some(taken) => {
                    let between = letters[taken.letters..at].iter();
                    let between = between.filter_map(|letter| said(letter).chars().next());
                    taken.text.extend(between);
                    taken.text.push_str(&value);
                    taken.units.end = last + 1;
                    taken.letters = end;
                    taken.placeholders.push(index);
                }
                None => {
                    // What stands before it in the unit it begins in is shown
                    // again with it.
                    let before = &reading.units[letter.unit].text[..letter.at];
                    out.push(Taken {
                        units: letter.unit..last + 1,
                        letters: end,
                        text: [before, &*value].concat(),
                        placeholders: vec![index],
                    });
                }
            }
            at = end;
        }
        for taken in &mut out {
            // And what stands after it in the one it ends in.
            let after = letters.get(taken.letters);
            if let Some(letter) = after.filter(|letter| letter.unit < taken.units.end) {
                taken
                    .text
                    .push_str(&reading.units[letter.unit].text[letter.at..]);
            }
        }
        out
    }

    /// Plans the text of `taken` in the place of its glyphs, and hands back the
    /// first of them, whose run shows it.
    fn replace(
        &mut self,
        stretch: &Stretch,
        reading: &Reading,
        taken: &Taken,
        path: &[usize],
    ) -> Option<Stood> {
        let units = reading.units.get(taken.units.clone())?;
        let places = crate::sort::set(units.iter().flat_map(|unit| unit.glyphs.clone()));
        let first = units.first()?.glyphs.start;
        let home = *stretch.glyphs.get(first)?;
        // The room is that of the glyphs that stand together with the first.
        let held = |at: &usize| places.contains(at);
        let begin = (0..first).rev().take_while(held).last().unwrap_or(first);
        let end = (first..stretch.glyphs.len()).take_while(held).last();
        let room = stretch.glyphs.get(begin..end? + 1)?;
        let from = room
            .iter()
            .map(|glyph| glyph.from)
            .fold(f64::INFINITY, f64::min);
        let to = room
            .iter()
            .map(|glyph| glyph.to)
            .fold(f64::NEG_INFINITY, f64::max);

        let mut runs: BTreeMap<usize, BTreeMap<usize, Stood>> = BTreeMap::new();
        for place in places {
            let glyph = *stretch.glyphs.get(place)?;
            runs.entry(glyph.run)
                .or_default()
                .insert(glyph.glyph, glyph);
        }
        // Two that one unit holds are shown together, as the first is to be.
        let align = taken.placeholders.first();
        let align = align.map_or_else(PlaceholderAlign::default, |index| {
            self.placeholders[*index].align
        });
        let plan = self.plans.entry(path.to_vec()).or_default();
        for (run, glyphs) in runs {
            let mut cuts: Vec<Range<usize>> = Vec::new();
            for glyph in glyphs.keys() {
                match cuts.last_mut().filter(|cut| cut.end == *glyph) {
                    Some(cut) => cut.end += 1,
                    None => cuts.push(*glyph..glyph + 1),
                }
            }
            let words = &mut plan.objects.entry(run).or_default().words;
            for cut in cuts {
                let shows = run == home.run && cut.contains(&home.glyph) && !taken.text.is_empty();
                let anchor = glyphs.get(&cut.start).filter(|_| shows);
                let value = anchor.map(|anchor| Value {
                    text: taken.text.clone(),
                    direction: direction_of(&taken.text, reading.direction),
                    room: (
                        (from - anchor.from) / anchor.em,
                        (to - anchor.from) / anchor.em,
                    ),
                    before: align.before(reading.direction),
                });
                words.cuts.push(Cut { glyphs: cut, value });
            }
        }
        Some(home)
    }

    /// Has the sequences `taken` took something of state what they read as with
    /// what stands there instead.
    fn restate(
        &mut self,
        reading: &Reading,
        taken: &[Taken],
        stating: &Stating<'_>,
        path: &[usize],
    ) {
        // Which text takes the place of each unit that is taken.
        let mut by: BTreeMap<usize, &Taken> = BTreeMap::new();
        for taken in taken {
            by.extend(taken.units.clone().map(|unit| (unit, taken)));
        }
        let within = |unit: &usize| reading.units[*unit].stated;
        let mut touched: BTreeMap<usize, Touched> = crate::sort::map(
            by.keys()
                .filter_map(within)
                .map(|of| (of, Touched::default())),
        );
        for (at, unit) in reading.units.iter().enumerate() {
            let Some(sequence) = unit.stated else {
                continue;
            };
            let Some(touched) = touched.get_mut(&sequence) else {
                continue;
            };
            touched.glyphs += unit.glyphs.len();
            let Some(taken) = by.get(&at) else {
                touched.reads.push_str(&unit.text);
                continue;
            };
            // What takes the place of several is where the first of them was.
            if taken.units.start == at {
                touched.reads.push_str(&taken.text);
                touched.found.extend(&taken.placeholders);
            }
            let ends = [taken.units.start, taken.units.end - 1];
            touched.partly |= ends.iter().any(|end| within(end) != Some(sequence));
        }
        for (sequence, touched) in touched {
            let Some((object, glyphs, states)) = stating.holds(sequence) else {
                continue;
            };
            let stated = self.stated((path.to_vec(), sequence), object, states);
            stated.reads = (touched.glyphs == glyphs).then_some(touched.reads);
            match &mut stated.found {
                Some(found) if !touched.partly => found.extend(touched.found),
                found => *found = None,
            }
        }
    }

    /// What is noted of `sequence`, which `object` stands in and `states` a text.
    fn stated(&mut self, sequence: Sequence, object: usize, states: &str) -> &mut Restating {
        self.stated.entry(sequence).or_insert_with(|| Restating {
            object,
            was: states.to_owned(),
            reads: None,
            found: Some(Vec::new()),
        })
    }

    /// Everything found, as edits of the streams that show it.
    fn planned(mut self) -> (Plans<'static>, Vec<PlaceholderPlace>) {
        for ((path, sequence), restating) in std::mem::take(&mut self.stated) {
            let Restating {
                object,
                was,
                reads,
                found,
            } = restating;
            let text = reads.or_else(|| self.replaced(&was, &found?));
            let stated = Stated { object, text };
            let plan = self.plans.entry(path).or_default();
            plan.stated.insert(sequence, stated);
        }
        (self.plans, self.places)
    }

    /// `text` with the values of the placeholders at `found` for the texts they
    /// stand for, each looked for after the one before it; `None` where one is
    /// not there.
    fn replaced(&self, text: &str, found: &[usize]) -> Option<String> {
        let units = [Unit {
            glyphs: 0..0,
            text: text.to_owned(),
            gap: 0.0,
            stated: None,
        }];
        let letters = text.char_indices().map(|(at, character)| Letter {
            character: spaced(character),
            unit: 0,
            at,
        });
        let letters: Vec<Letter> = letters.collect();
        let place = |letter: usize| letters.get(letter).map_or(text.len(), |letter| letter.at);
        let mut out = String::new();
        let mut done = 0;
        for index in found {
            let wanted = &self.wanted[*index];
            let (begin, end) = (done..letters.len())
                .find_map(|begin| Some((begin, ends(wanted, &letters, &units, begin)?)))?;
            out.push_str(&text[place(done)..place(begin)]);
            out.push_str(&one_line(&self.placeholders[*index].value));
            done = end;
        }
        out.push_str(&text[place(done)..]);
        Some(out)
    }
}

/// Puts in order what `plan` cuts out of the runs of `stream`, takes a run off
/// that shows nothing more, and has the sequences inside one that states a text
/// for them state nothing.
fn settled(plan: &mut Plan<'_>, stream: &Stream<'_>, stating: &Stating<'_>) {
    let read = stream.read;
    let mut walked = HashSet::new();
    for (index, wanted) in &mut plan.objects {
        let Some(object) = read.objects.get(*index) else {
            continue;
        };
        let cuts = &mut wanted.words.cuts;
        crate::sort::by_key(cuts, |cut| cut.glyphs.start);
        if let Drawn::Text(run) = &object.kind {
            let gone: usize = cuts.iter().map(|cut| cut.glyphs.len()).sum();
            if gone == run.glyphs.len() && cuts.iter().all(|cut| cut.value.is_none()) {
                cuts.clear();
                wanted.removed = true;
            }
        }
        // What the outermost of them states is all a reader takes: one inside it
        // is left with nothing to say that is not so any more.
        let states = stating.around(*index);
        let mut inside = object.scope.filter(|_| states.is_some());
        while let Some(scope) = inside.filter(|at| Some(*at) != states && walked.insert(*at)) {
            if stating.text(scope).is_some() {
                let stated = Stated {
                    object: *index,
                    text: None,
                };
                plan.stated.insert(scope, stated);
            }
            inside = read.scopes.get(scope).and_then(|scope| scope.around);
        }
    }
}

/// Up to which of `letters`, characters of `units`, the text `wanted` goes from
/// the one at `begin`, where it is what stands there.
fn ends(wanted: &[char], letters: &[Letter], units: &[Unit], begin: usize) -> Option<usize> {
    // Whether a reader sees a space before the letter where none is shown.
    let gapped = |at: usize| {
        letters.get(at).is_some_and(|letter| {
            letter.at == 0 && at > begin && units[letter.unit].gap > INSERTED_SPACE_GAP
        })
    };
    let mut at = begin;
    let mut spaced = false;
    for character in wanted {
        if *character == ' ' {
            let shown = letters[at..].iter().take_while(|l| l.character == ' ');
            let shown = shown.count();
            if shown == 0 && !gapped(at) {
                return None;
            }
            at += shown;
            spaced = true;
            continue;
        }
        let letter = letters.get(at)?;
        if letter.character != *character || (gapped(at) && !spaced) {
            return None;
        }
        at += 1;
        spaced = false;
    }
    (at > begin).then_some(at)
}

/// White space of any kind as a space.
fn spaced(character: char) -> char {
    match character.is_whitespace() {
        true => ' ',
        false => character,
    }
}

/// A value on one line: what breaks a line, or stops at a tab, is a space.
pub(super) fn one_line(value: &str) -> String {
    let value = value.replace("\r\n", "\n");
    let characters = value.chars().map(|character| {
        let breaks = matches!(character, '\u{85}' | '\u{2028}' | '\u{2029}');
        let is_space = breaks || (character.is_control() && character.is_whitespace());
        if is_space {
            ' '
        } else {
            character
        }
    });
    characters.collect()
}

/// The direction of a paragraph of `text`: by its first strong character, or
/// `around`'s where it has none.
pub(super) fn direction_of(text: &str, around: BaseDirection) -> BaseDirection {
    let strong = text
        .chars()
        .find_map(|character| match bidi_class(character) {
            BidiClass::L => Some(BaseDirection::LeftToRight),
            BidiClass::R | BidiClass::AL => Some(BaseDirection::RightToLeft),
            _ => None,
        });
    strong.unwrap_or(around)
}
