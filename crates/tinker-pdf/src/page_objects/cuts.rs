//! Glyphs taken out of a run and a text shown in their place, the run's other
//! glyphs staying as they are, where they are
//! (`docs/design/page-objects.md`, "Text found on a line"); and a run whose glyphs,
//! and the texts it shows beside them, each stand where a paragraph has them
//! (`docs/design/text-editing.md`, "Writing it back").

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::objects::{self, DrawnState};
use tinker_pdf_content::{write_operation, FontSource, GraphicsState, Matrix, TextState, Token};
use tinker_pdf_cos::Object;
use tinker_pdf_shape::bidi::BaseDirection;

use super::carry::{Carry, Drawn};
use super::codes::Lacks;
use super::parameters::{set_here, Parameter, Parameters};
use super::placeholders::{direction_of, one_line};
use super::remove::numbers_to;
use super::rewrite::Rewrite;
use super::scope::Scope;
use super::setting::{along, Dress, Other, Set, Setter, Showing};
use super::stretch::{written, Stretch, Written};
use super::text::{lacking, language_of, put_back, Run, Shown};
use super::{EditError, ObjectKind, ShownGlyph};
use crate::fonts::reserved_reference;
use crate::resources::PageResources;
use crate::DocumentEditor;

/// Glyphs of a run something else is to be shown in place of.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    /// Which they are.
    pub(super) glyphs: Range<usize>,
    /// What is shown for them; `None` where another run shows it, or nothing
    /// does.
    pub(super) value: Option<Value>,
}

/// A text shown in the place of glyphs.
#[derive(Clone, Debug)]
pub(super) struct Value {
    /// It, on one line.
    pub(super) text: String,
    /// The direction of the paragraph it is a line of.
    pub(super) direction: BaseDirection,
    /// Where what it stands for begins and ends, in ems along the baseline from
    /// where the first of the glyphs is placed.
    pub(super) room: (f64, f64),
    /// How much of what it leaves of that is before it: none, half or all.
    pub(super) before: f64,
}

/// Something a run shows at a place of its own.
#[derive(Clone, Debug)]
pub(super) struct Item {
    /// The run it is of, by its place in the stream: the one that shows it, or another whose
    /// state it is shown in all the same.
    pub(super) run: usize,
    /// The glyph of that run it is placed by, and how far from where that stands it
    /// begins, in the page's default user space.
    pub(super) beside: usize,
    pub(super) by: (f64, f64),
    pub(super) puts: Puts,
    /// The text that is stated from it on (14.9.4), and whether one that is ends after it.
    pub(super) states: Option<String>,
    pub(super) ends: bool,
}

impl Item {
    /// The glyphs `places` of the run at `run`, `by` as far on.
    pub(super) fn kept(run: usize, places: Range<usize>, by: (f64, f64)) -> Item {
        Item {
            run,
            beside: places.start,
            by,
            puts: Puts::Kept(places),
            states: None,
            ends: false,
        }
    }

    /// Whether `next` is the glyphs of its run that come after its own, as far moved, and
    /// nothing is stated of either.
    pub(super) fn goes_on(&self, next: &Item) -> bool {
        let as_far = (self.run, self.by) == (next.run, next.by);
        let is_plain = self.states.is_none() && next.states.is_none() && !self.ends;
        match (&self.puts, &next.puts) {
            (Puts::Kept(own), Puts::Kept(next)) => as_far && is_plain && own.end == next.start,
            _ => false,
        }
    }

    /// Has it show what `next` does as well, which comes after it.
    pub(super) fn extend(&mut self, next: &Item) {
        if let (Puts::Kept(own), Puts::Kept(next)) = (&mut self.puts, &next.puts) {
            own.end = next.end;
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Puts {
    /// Glyphs the run it is of shows already, the first of them the one it is placed by.
    Kept(Range<usize>),
    /// A text set as that run shows its own.
    Set(Rc<Set>),
}

/// A run something is shown as: its glyphs again, or a text set in its state.
struct Voice<'v> {
    state: &'v DrawnState,
    operands: &'v [Token],
    written: Vec<Written>,
    /// How far on from where something stands in its text space it stands in that of the run
    /// that shows it.
    off: (f64, f64),
    /// What there is to see of its state.
    shows: Parameters,
}

impl<'v> Voice<'v> {
    /// The run at `index` of the stream being rewritten, for one shown in `shown_in`.
    fn of(
        rewrite: &Rewrite<'v>,
        index: usize,
        shown_in: &DrawnState,
    ) -> Result<Voice<'v>, EditError> {
        let partly = || EditError::PartlyRead {
            object: rewrite.id(index),
        };
        let object = rewrite.read.objects.get(index).ok_or_else(partly)?;
        let objects::ObjectKind::Text(run) = &object.kind else {
            return Err(partly());
        };
        let state = &*object.state;
        let text = &state.graphics.text;
        let name = text.font.as_deref().unwrap_or_default();
        let (font, _) = rewrite.stream.names.named_font(name).ok_or_else(partly)?;
        let (own, shown_in) = (&state.matrix, &shown_in.matrix);
        let off = match own == shown_in {
            true => (0.0, 0.0),
            false => {
                let by = (own.e - shown_in.e, own.f - shown_in.f);
                let off = moved(&Matrix::IDENTITY, by, shown_in);
                let off = off.ok_or_else(|| rewrite.singular(index))?;
                (off.e, off.f)
            }
        };
        Ok(Voice {
            state,
            operands: run.shown().1,
            written: written(run, text, &font, &rewrite.stream.names).ok_or_else(partly)?,
            off,
            shows: rewrite.known.shows(rewrite.stream, object).by,
        })
    }

    /// The text matrix its glyph at `at` is placed by, in the text space it is shown in.
    fn from(&self, at: usize) -> Option<Matrix> {
        let from = self.written.get(at)?.from;
        let (x, y) = self.off;
        Some(Matrix {
            e: from.e + x,
            f: from.f + y,
            ..from
        })
    }
}

/// What a run shows with each of `items` where that is to stand, and nothing else.
pub(super) fn laid(
    rewrite: &Rewrite<'_>,
    edited: &Run<'_>,
    state: &DrawnState,
    items: &[Item],
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<Shown, EditError> {
    let &Run { index, run, .. } = edited;
    let mut voices: BTreeMap<usize, Voice<'_>> = BTreeMap::new();
    let mut wears: BTreeMap<usize, Wears<'_, '_>> = BTreeMap::new();
    for of in crate::sort::set(items.iter().map(|item| item.run)) {
        let voice = Voice::of(rewrite, of, state)?;
        wears.insert(of, Wears::of(rewrite, of, voice.state));
        voices.insert(of, voice);
    }
    let object = rewrite.id(index);
    let own = Drawn {
        streams: rewrite.streams,
        state,
    };
    let unsure = rewrite.above.less(set_here(state));
    let mut carry = Carry::new(own, editor, scope, rewrite.known, &object, unsure);
    // As which run what comes next would be shown, and what has been another's than its own.
    let (mut last, mut others) = (index, Parameters::default());
    let mut kept = Kept {
        text: &state.graphics.text,
        vertical: run.vertical,
        operands: &[],
        written: &[],
        showing: Showing::default(),
        pen: run.placed,
        is_placed: false,
    };
    for item in items {
        let (Some(voice), Some(wears)) = (voices.get(&item.run), wears.get_mut(&item.run)) else {
            continue;
        };
        if let Some(text) = &item.states {
            kept.showing.begin_stating(text);
        }
        if item.run != last {
            let drawn = Drawn {
                state: voice.state,
                ..own
            };
            let shows = match item.run == index {
                true => others,
                false => voice.shows,
            };
            carry.settle(&drawn, shows)?;
            others = others | shows;
            kept.showing.run(&std::mem::take(&mut carry.out));
            last = item.run;
        }
        let text = &voice.state.graphics.text;
        (kept.text, kept.operands, kept.written) = (text, voice.operands, &voice.written);
        let from = voice.from(item.beside);
        let from = from.ok_or_else(|| EditError::PartlyRead {
            object: rewrite.id(item.run),
        })?;
        match item.by {
            (0.0, 0.0) => kept.stay(&from),
            by => {
                let place = moved(&from, by, &state.graphics.ctm);
                kept.place(&place.ok_or_else(|| rewrite.singular(index))?);
            }
        }
        match &item.puts {
            Puts::Kept(places) => kept.again(places.clone()),
            Puts::Set(set) => {
                wears.take(set, editor, carry.scope)?;
                kept.showing.glyphs(&set.glyphs, &wears.dress, text);
                kept.pen = set.after(text, kept.pen, run.vertical);
            }
        }
        if item.ends {
            kept.showing.end_stating();
        }
    }
    carry.restore(others)?;
    kept.showing.run(&carry.out);
    let (pen, is_placed) = (kept.pen, kept.is_placed);
    let shown = Shown::of(state.graphics.clone(), kept.showing.finish()).ending(pen);
    Ok(match is_placed {
        true => shown.placed(),
        false => shown,
    })
}

/// The text matrix `from` with what it places `by` as far from there, in the space
/// `ctm` maps to; `None` where that maps all of it onto a line.
fn moved(from: &Matrix, (x, y): (f64, f64), ctm: &Matrix) -> Option<Matrix> {
    let turns = ctm.a * ctm.d - ctm.b * ctm.c;
    let e = from.e + (x * ctm.d - y * ctm.c) / turns;
    let f = from.f + (y * ctm.a - x * ctm.b) / turns;
    let sound = turns != 0.0 && e.is_finite() && f.is_finite();
    sound.then_some(Matrix { e, f, ..*from })
}

/// What a run shows with `cuts` made in it, in their order: its own strings up
/// to each, the text in the place of the glyphs cut, and its own strings on from
/// the glyph after them, which stands where it stood.
pub(super) fn cut(
    rewrite: &Rewrite<'_>,
    edited: &Run<'_>,
    state: &DrawnState,
    cuts: &[Cut],
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<Shown, EditError> {
    let &Run { index, run, .. } = edited;
    let resources = edited.resources;
    let partly = || EditError::PartlyRead {
        object: rewrite.id(index),
    };
    let ObjectKind::Text(own) = &edited.object.kind else {
        return Err(EditError::NotText {
            object: rewrite.id(index),
        });
    };
    let text = &state.graphics.text;
    let name = text.font.as_deref().unwrap_or_default();
    let (font, _) = resources.named_font(name).ok_or_else(partly)?;
    let written = written(run, text, &font, resources).ok_or_else(partly)?;
    let (known, vertical) = (rewrite.known, run.vertical);
    let language = language_of(rewrite.streams, index, editor);
    let own = &own.glyphs;
    let setter = Setter::of(resources, text, vertical, own, language, known);
    let mut setter = setter.ok_or_else(partly)?.editing(editor);
    let mut wears = Wears::of(rewrite, index, state);
    let mut kept = Kept {
        text,
        vertical: run.vertical,
        operands: run.shown().1,
        written: &written,
        showing: Showing::default(),
        pen: run.placed,
        is_placed: false,
    };
    // White space that nothing shows, and nothing before it says.
    let mut unsaid = String::new();
    let mut at = 0;
    for cut in cuts {
        let places = at..cut.glyphs.start;
        at = cut.glyphs.end;
        let Some(value) = &cut.value else {
            kept.keep_beside(own, places, &mut unsaid, "");
            continue;
        };
        let begins = written.get(cut.glyphs.start).ok_or_else(partly)?.from;
        let set = setter
            .set(&value.text, value.direction)
            .map_err(|lacks| lacking(rewrite.id(index), lacks, resources, name))?;
        let gap = if set.is_gap() { &*value.text } else { "" };
        kept.keep_beside(own, places, &mut unsaid, gap);
        wears.take(&set, editor, scope)?;
        let (begin, end) = value.room;
        let left = end - begin - set.length(text, vertical);
        let number = along(begin + value.before * left, vertical);
        kept.go_to(&text.adjusted(&begins, number, vertical));
        kept.showing.glyphs(&set.glyphs, &wears.dress, text);
        kept.pen = set.after(text, kept.pen, vertical);
    }
    kept.keep_beside(own, at..written.len(), &mut unsaid, "");
    let shown = Shown::of(state.graphics.clone(), kept.showing.finish());
    Ok(wears.leaving(shown, kept.pen))
}

/// What a run shows with `text` in the place of all it did, or what that read as where
/// it is `None`, set as a value is: in the font `graphics` has, which `selects` selects
/// where it is not as the run's own is.
pub(super) fn whole(
    rewrite: &Rewrite<'_>,
    edited: &Run<'_>,
    graphics: GraphicsState,
    selects: Vec<u8>,
    text: Option<&str>,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<Shown, EditError> {
    let &Run { index, run, .. } = edited;
    let resources = edited.resources;
    let (Some(drawn), ObjectKind::Text(own)) =
        (rewrite.read.objects.get(index), &edited.object.kind)
    else {
        return Err(EditError::NotText {
            object: rewrite.id(index),
        });
    };
    let stood = Stretch::of_run(drawn, index, resources);
    let reads = stood.as_ref().map(|stood| stood.reads_as(rewrite.read));
    let (says, direction) = match reads {
        Some((says, direction)) => (says, direction),
        None => (own.text.clone(), BaseDirection::LeftToRight),
    };
    let says = text.map_or(says, one_line);

    let names: &PageResources = resources;
    let (state, was) = (&graphics.text, &drawn.state.graphics.text);
    let name = state.font.as_deref().unwrap_or_default();
    let vertical = FontSource::is_vertical(names, name);
    // Its own glyphs say which code it shows a character by.
    let own: &[ShownGlyph] = match state.font == was.font {
        true => &own.glyphs,
        false => &[],
    };
    let language = language_of(rewrite.streams, index, editor);
    let refused = |lacks| lacking(rewrite.id(index), lacks, resources, name);
    let setter = Setter::of(resources, state, vertical, own, language, rewrite.known);
    let first = || Lacks::Code(says.chars().next().unwrap_or_default());
    let mut setter = setter.ok_or_else(|| refused(first()))?.editing(editor);
    let set = setter
        .set(&says, direction_of(&says, direction))
        .map_err(refused)?;
    let mut wears = Wears::of(rewrite, index, &drawn.state);
    wears.dress.own.clone_from(&selects);
    wears.take(&set, editor, scope)?;

    // It begins where the run did, or ends where that did where it read from there.
    let room = stood.filter(|_| vertical == run.vertical && state.size != 0.0);
    let room = room.and_then(|stood| stood.room_from(0));
    let begin = room.map_or(0.0, |(from, to)| match direction {
        BaseDirection::RightToLeft => to * was.size / state.size - set.length(state, vertical),
        _ => from * was.size / state.size,
    });
    let mut showing = Showing::default();
    let mut pen = run.placed;
    let number = along(begin, vertical);
    if number != 0.0 {
        showing.number(number);
        pen = state.adjusted(&pen, number, vertical);
    }
    showing.glyphs(&set.glyphs, &wears.dress, state);
    let pen = set.after(state, pen, vertical);
    let operators = [selects, showing.finish()].concat();
    Ok(wears.leaving(Shown::of(graphics.clone(), operators), pen))
}

/// The fonts that what a run shows is in besides its own, as it is gathered.
struct Wears<'w, 'r> {
    rewrite: &'w Rewrite<'r>,
    /// The run, and the state it is shown in.
    index: usize,
    state: &'w DrawnState,
    dress: Dress,
    /// Whether it is shown by a code its own font has yet to say something of.
    gains: bool,
}

impl<'w, 'r> Wears<'w, 'r> {
    fn of(rewrite: &'w Rewrite<'r>, index: usize, state: &'w DrawnState) -> Self {
        Wears {
            rewrite,
            index,
            state,
            dress: Dress::default(),
            gains: false,
        }
    }

    /// Has the run be shown in each font `set` is, by a name `scope` has or takes for it,
    /// and its caller told of it.
    fn take(
        &mut self,
        set: &Set,
        editor: &DocumentEditor,
        scope: &mut Scope,
    ) -> Result<(), EditError> {
        let Wears {
            rewrite,
            index,
            state,
            dress,
            gains,
        } = self;
        *gains |= set.gains();
        let faces = &rewrite.known.faces;
        for warning in set.warnings(&rewrite.id(*index)) {
            faces.warn(warning);
        }
        for (font, em) in set.fonts() {
            if dress.fonts.contains_key(font) {
                continue;
            }
            let name = match font {
                Other::Added(font) => {
                    let Some(object) = faces.object(*font) else {
                        continue;
                    };
                    scope.font(editor, Object::Ref(object))
                }
                Other::Named(name) => {
                    // One that only a graphics state selects (8.4.5) has no name for `Tf`.
                    let is_named = scope.named(editor, b"Font", name).is_some();
                    match reserved_reference(name).filter(|_| !is_named) {
                        Some(object) => scope.font(editor, Object::Ref(object)),
                        None => name.to_vec(),
                    }
                }
            };
            let size = state.graphics.text.size * em;
            let operands = [Token::Name(name), Token::Number(size)];
            let mut selects = Vec::new();
            write_operation(&mut selects, &operands, b"Tf");
            dress.fonts.insert(font.clone(), selects);
        }
        if !dress.fonts.is_empty() && dress.own.is_empty() {
            let font = Parameters::of(&[Parameter::Font]);
            dress.own = put_back(rewrite, *index, state, font, editor, scope)?;
        }
        Ok(())
    }

    /// `shown`, which leaves the pen at `pen`: that is said where it names a font the
    /// stream was not read with, or shows a code of one that says more by then, and so
    /// cannot be run to see where it does.
    fn leaving(&self, shown: Shown, pen: Matrix) -> Shown {
        match self.dress.fonts.is_empty() && !self.gains {
            true => shown,
            false => shown.ending(pen),
        }
    }
}

/// How far off a baseline what stands on it may be worked out to be, in ems, and how
/// far from where it is to stand it is not moved for, in thousandths of one: a
/// thousandth of a pixel is more than either.
const ROUNDED: f64 = 1e-6;
const UNMOVED: f64 = 0.01;

/// A run's own operands being shown again, less what is cut out of them.
struct Kept<'k> {
    text: &'k TextState,
    vertical: bool,
    operands: &'k [Token],
    written: &'k [Written],
    showing: Showing,
    /// Where what is shown so far leaves the pen.
    pen: Matrix,
    /// Whether a `Tm` has put it anywhere.
    is_placed: bool,
}

impl Kept<'_> {
    /// How far on from the pen `place` is, by the number that moves it there, and how
    /// far off the baseline, in ems; `None` where the pen draws nothing, or what it does
    /// turned or stretched otherwise.
    fn off(&self, place: &Matrix) -> Option<(f64, f64)> {
        let Matrix { a, b, c, d, e, f } = self.pen;
        if (a, b, c, d) != (place.a, place.b, place.c, place.d) {
            return None;
        }
        let (x, y, turns) = (place.e - e, place.f - f, a * d - b * c);
        let across = (x * d - y * c) / turns / (self.text.size * self.text.horizontal_scale);
        let up = (y * a - x * b) / turns / self.text.size;
        // 9.4.3: a number is taken from where the pen is, in either writing mode.
        let (number, off) = match self.vertical {
            true => (-1000.0 * up, across),
            false => (-1000.0 * across, up),
        };
        (number.is_finite() && off.is_finite()).then_some((number, off))
    }

    /// Has the pen stand at `place` as nearly as is to be seen: by a number where that is
    /// on the baseline it is on, and by the matrix itself where it is not.
    fn place(&mut self, place: &Matrix) {
        match self.off(place) {
            Some((number, off)) if off.abs() <= ROUNDED => {
                if number.abs() >= UNMOVED {
                    let number = (number * 1000.0).round() / 1000.0;
                    self.showing.number(number);
                    self.pen = self.text.adjusted(&self.pen, number, self.vertical);
                }
            }
            _ => self.put(&self.rounded(place)),
        }
    }

    /// `place` in as few digits as say where it is to be seen to be.
    fn rounded(&self, place: &Matrix) -> Matrix {
        let Matrix { a, b, c, d, e, f } = *place;
        let em = [a, b, c, d].into_iter().map(f64::abs).fold(0.0, f64::max);
        let em = em * self.text.size.abs();
        let mut parts: f64 = 1.0;
        while parts * em * ROUNDED < 1.0 && parts < 1e15 {
            parts *= 10.0;
        }
        let near = |at: f64| match (at * parts).round() / parts {
            near if near.is_finite() => near,
            _ => at,
        };
        Matrix {
            e: near(e),
            f: near(f),
            ..*place
        }
    }

    /// Has it stand at `place` exactly, where the run had it.
    fn stay(&mut self, place: &Matrix) {
        let on = self.off(place);
        match on.is_some_and(|(_, off)| off.abs() <= ROUNDED) {
            true => self.go_to(place),
            false => self.put(place),
        }
        if self.pen != *place {
            self.put(place);
        }
    }

    fn put(&mut self, place: &Matrix) {
        self.showing.place(place);
        (self.pen, self.is_placed) = (*place, true);
    }

    /// Shows the glyphs at `places` as the run does, the first of them where the pen
    /// stands.
    fn again(&mut self, places: Range<usize>) {
        let kept = self.written.get(places).unwrap_or_default();
        let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
            return;
        };
        let mut glyphs = kept.iter().peekable();
        for string in first.string..=last.string {
            match self.operands.get(string) {
                Some(Token::Number(number)) => {
                    self.showing.number(*number);
                    self.pen = self.text.adjusted(&self.pen, *number, self.vertical);
                }
                Some(Token::String(bytes)) => {
                    let mut shown = Vec::new();
                    while let Some(glyph) = glyphs.next_if(|glyph| glyph.string == string) {
                        shown.extend(bytes.get(glyph.bytes.clone()).unwrap_or_default());
                        self.pen = glyph.moves.after(self.text, &self.pen, self.vertical);
                    }
                    self.showing.string(&shown);
                }
                _ => {}
            }
        }
    }

    fn go_to(&mut self, place: &Matrix) {
        for number in numbers_to(self.text, &self.pen, place, self.vertical) {
            self.showing.number(number);
            self.pen = self.text.adjusted(&self.pen, number, self.vertical);
        }
    }

    /// Shows the glyphs at `places` where they stood, and moves on by the numbers
    /// after them to where the next stood.
    fn keep(&mut self, places: Range<usize>) {
        let kept = self.written.get(places.clone()).unwrap_or_default();
        let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
            return;
        };
        self.go_to(&first.from);
        let next = self.written.get(places.end);
        let until = next.map_or(self.operands.len(), |next| next.string);
        for string in first.string..until.max(last.string + 1) {
            match self.operands.get(string) {
                Some(Token::Number(number)) => self.showing.number(*number),
                Some(Token::String(bytes)) if string <= last.string => {
                    let from = match string == first.string {
                        true => first.bytes.start,
                        false => 0,
                    };
                    let to = match string == last.string {
                        true => last.bytes.end,
                        false => bytes.len(),
                    };
                    self.showing.string(bytes.get(from..to).unwrap_or_default());
                }
                _ => {}
            }
        }
        // Where the interpreter had it, whichever way the numbers got there.
        self.pen = next.map_or_else(|| self.end(last), |next| next.from);
    }

    /// The same, the first of them that says something stated with the white space `before`
    /// it as well, and the last with what comes `after` it, which nothing shows either
    /// (14.9.4). Where none does, both are left in `before`. `own` are the run's glyphs.
    fn keep_beside(
        &mut self,
        own: &[ShownGlyph],
        places: Range<usize>,
        before: &mut String,
        after: &str,
    ) {
        let text = |at: usize| own.get(at).map_or("", |glyph| &*glyph.text);
        let mut says = places.clone().filter(|at| !text(*at).is_empty());
        let Some(first) = says.next() else {
            before.push_str(after);
            return self.keep(places);
        };
        let last = says.next_back().unwrap_or(first);
        let mut states: BTreeMap<usize, String> = BTreeMap::new();
        if !before.is_empty() {
            states.insert(first, std::mem::take(before) + text(first));
        }
        if !after.is_empty() {
            let own = states.entry(last).or_insert_with(|| text(last).to_owned());
            own.push_str(after);
        }
        let mut at = places.start;
        for (place, says) in states {
            self.keep(at..place);
            self.showing.begin_stating(&says);
            self.keep(place..place + 1);
            self.showing.end_stating();
            at = place + 1;
        }
        self.keep(at..places.end);
    }

    /// Where the numbers after the last glyph of all leave the pen.
    fn end(&self, last: &Written) -> Matrix {
        let after = self.operands.get(last.string + 1..).unwrap_or_default();
        let numbers = after.iter().filter_map(|operand| match operand {
            Token::Number(number) => Some(*number),
            _ => None,
        });
        numbers.fold(last.to, |pen, number| {
            self.text.adjusted(&pen, number, self.vertical)
        })
    }
}
