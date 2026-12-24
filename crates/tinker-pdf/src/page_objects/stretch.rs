//! Text as it stands: the glyphs of one stream's runs gathered along each
//! baseline in the order they are drawn, and what a stretch of them reads as
//! (`docs/design/page-objects.md`, "Text found on a line"); and those of a
//! paragraph put on its lines, whatever order they are drawn in
//! (`docs/design/text-editing.md`, "What a paragraph is").

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Bound, Range};

use tinker_pdf_content::objects::{Object, ObjectKind, StreamObjects, TextRun};
use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_content::{FontSource, Matrix, TextState, Token};
use tinker_pdf_cos::{Font, FontKind};
use tinker_pdf_shape::bidi::{drawn_reading, logical_order, BaseDirection};
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use super::carry::Stream;
use super::setting::SOFT_HYPHEN;
use super::stands_for::shared;
use crate::resources::PageResources;
use crate::text_order::paragraph::holds_letter_of;

/// How far a glyph moves the pen that shows it, as the interpreter has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moves {
    /// Its displacement at the size it is shown ([`tinker_pdf_content::Glyph::advance`]).
    pub(super) advance: f64,
    /// Whether word spacing goes with it (9.3.3).
    pub(super) spaced: bool,
    /// Whether a procedure draws it (9.6.5).
    pub(super) procedure: bool,
}

impl Moves {
    /// That of `code`, `spaced` as a word is or not, shown in the font `name` of
    /// `resources` at `size`; the font writes down a column, or not, as `vertical`
    /// says.
    pub(super) fn of(
        resources: &PageResources,
        name: &[u8],
        code: u32,
        spaced: bool,
        size: f64,
        vertical: bool,
    ) -> Moves {
        let font = resources.named_font(name);
        let width = font.map_or(0.0, |(font, _)| font.width_of(code).0);
        let procedure = resources.procedure(name, code);
        let advance = match &procedure {
            Some(drawn) => width * drawn.matrix.a * size,
            None if vertical => {
                FontSource::vertical_metrics(resources, name, code).2 / 1000.0 * size
            }
            None => width / 1000.0 * size,
        };
        Moves {
            advance,
            spaced,
            procedure: procedure.is_some(),
        }
    }

    /// Where the pen at `pen` is after it, in the state `text`.
    pub(super) fn after(&self, text: &TextState, pen: &Matrix, vertical: bool) -> Matrix {
        match self.procedure {
            true => text.advanced_by_procedure(pen, self.spaced, self.advance),
            false => text.advanced(pen, self.spaced, self.advance, vertical),
        }
    }
}

/// How a run writes one glyph it shows, and where the pen stands either side of
/// it.
#[derive(Clone, Debug)]
pub(super) struct Written {
    /// The string that holds its code, by its place among what the run shows
    /// from its first string on ([`TextRun::shown`]).
    pub(super) string: usize,
    /// Its code in that string.
    pub(super) bytes: Range<usize>,
    /// How far it moves the pen.
    pub(super) moves: Moves,
    /// The text matrix it is placed by.
    pub(super) from: Matrix,
    /// The text matrix it leaves, moved on by its spacing as well.
    pub(super) to: Matrix,
}

/// How `run`, shown in `font` under `state` by the names `names`, writes each glyph it
/// shows, in order; `None` where the interpreter has read its operands otherwise, or not
/// all of them.
pub(super) fn written(
    run: &TextRun,
    state: &TextState,
    font: &Font,
    names: &PageResources,
) -> Option<Vec<Written>> {
    let name = state.font.as_deref().unwrap_or_default();
    // A Type 3 font has a procedure for the codes it names alone.
    let draws = |code| font.kind() == FontKind::Type3 && names.procedure(name, code).is_some();
    let mut pen = run.placed;
    let mut shown = run.glyphs.iter();
    let mut out = Vec::with_capacity(run.glyphs.len());
    for (string, operand) in run.shown().1.iter().enumerate() {
        match operand {
            Token::Number(number) => pen = state.adjusted(&pen, *number, run.vertical),
            Token::String(bytes) => {
                let mut at = 0;
                for read in font.decode(bytes) {
                    let glyph = shown.next().filter(|glyph| glyph.code == read.code)?;
                    let end = at + usize::from(read.bytes);
                    let moves = Moves {
                        advance: glyph.advance,
                        spaced: read.takes_word_spacing(),
                        procedure: draws(read.code),
                    };
                    let to = moves.after(state, &pen, run.vertical);
                    out.push(Written {
                        string,
                        bytes: at..end,
                        moves,
                        from: pen,
                        to,
                    });
                    (pen, at) = (to, end);
                }
            }
            _ => {}
        }
    }
    // The pen says whether this is what the interpreter did.
    let all = run.complete && shown.next().is_none() && pen == run.after.text;
    all.then_some(out)
}

/// How far off a baseline a glyph still stands on it, in ems, as extraction has
/// it: a figure raised or lowered is on the line it interrupts.
const OFF_BASELINE: f64 = 0.5;

/// The sine of the angle two baselines may turn from one another by.
const TURNED: f64 = 0.01;

/// The line a run is shown along, in the space of its stream.
#[derive(Clone, Copy, Debug)]
pub(super) struct Baseline {
    /// Which way its text goes on, of length one.
    pub(super) along: (f64, f64),
    /// Which side of that the heads of its letters are, or the right side of a
    /// column: 1 for the left, and -1 for the right, where the text is mirrored.
    up: f64,
    /// How far it stands from the origin, to that side.
    pub(super) across: f64,
    /// An em across it.
    pub(super) tall: f64,
    pub(super) vertical: bool,
}

/// How far `(x, y)` is from where both are nothing: the root of a sum of squares, which IEEE
/// 754 rounds alike on every target, where each platform's library rounds its `hypot` in its
/// own way (ruling 4).
pub(super) fn length((x, y): (f64, f64)) -> f64 {
    (x * x + y * y).sqrt()
}

impl Baseline {
    /// The one a glyph placed by `text` under `ctm` stands on, and how long an
    /// em is along it; `None` for one with no direction.
    pub(super) fn of(
        text: &Matrix,
        ctm: &Matrix,
        state: &TextState,
        vertical: bool,
    ) -> Option<(Baseline, f64)> {
        let placed = text.then(ctm);
        let across = length((placed.a, placed.b)) * state.size * state.horizontal_scale;
        let down = length((placed.c, placed.d)) * state.size;
        let ((x, y), em, tall) = match vertical {
            // 9.4.4: a column goes down.
            true => ((-placed.c, -placed.d), down, across),
            false => ((placed.a, placed.b), across, down),
        };
        let long = length((x, y)) * em.signum();
        let along = (x / long, y / long);
        let turns = (placed.a * placed.d - placed.b * placed.c) * state.horizontal_scale;
        let up = if turns < 0.0 { -1.0 } else { 1.0 };
        let baseline = Baseline {
            along,
            up,
            across: up * (along.0 * placed.f - along.1 * placed.e),
            tall: tall.abs(),
            vertical,
        };
        let numbers = [along.0, along.1, baseline.across, baseline.tall, em];
        let sound = em != 0.0 && numbers.iter().all(|number| number.is_finite());
        sound.then_some((baseline, em.abs()))
    }

    /// Where a point stands along it.
    pub(super) fn at(&self, (x, y): (f64, f64)) -> f64 {
        self.along.0 * x + self.along.1 * y
    }

    /// Where it stands across it, as [`Baseline::across`] has it.
    pub(super) fn off(&self, (x, y): (f64, f64)) -> f64 {
        self.up * (self.along.0 * y - self.along.1 * x)
    }

    /// The point that stands at `along` along it and is at `across` as
    /// [`Baseline::across`] has it.
    pub(super) fn point(&self, (along, across): (f64, f64)) -> (f64, f64) {
        let ((x, y), across) = (self.along, self.up * across);
        (along * x - across * y, along * y + across * x)
    }

    /// Whether text goes on along `other` the way it does along this one.
    fn is_along(&self, other: &Baseline) -> bool {
        let ((x, y), (other_x, other_y)) = (self.along, other.along);
        let turned = (x * other_y - y * other_x).abs() > TURNED || x * other_x + y * other_y < 0.0;
        (self.vertical, self.up) == (other.vertical, other.up) && !turned
    }

    /// How far off this one what stands on it may be drawn, by a glyph of
    /// `other`.
    pub(super) fn give(&self, other: &Baseline) -> f64 {
        OFF_BASELINE * self.tall.max(other.tall)
    }

    /// Whether what stands on `other` stands on this one too.
    fn holds(&self, other: &Baseline) -> bool {
        self.is_along(other) && (self.across - other.across).abs() <= self.give(other)
    }
}

/// What a glyph stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    /// Nothing its font has a text for: what is drawn over a letter that says it all, as
    /// the dots of one are in a font that has them apart, or a picture.
    Nothing,
    /// White space.
    Space,
    /// A mark, which is drawn over a letter and takes no room of its own.
    Mark,
    Letter,
}

impl Says {
    fn of(text: &str) -> Says {
        match text.chars().next() {
            None => Says::Nothing,
            Some(first) if bidi_class(first) == BidiClass::NSM => Says::Mark,
            Some(_) if text.chars().all(char::is_whitespace) => Says::Space,
            Some(_) => Says::Letter,
        }
    }
}

/// A glyph where it stands on its baseline.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stood {
    /// The run that shows it, by its place in the stream.
    pub(super) run: usize,
    /// Which of the run's glyphs it is.
    pub(super) glyph: usize,
    /// Where it begins along the baseline, and where it ends, the spacing after
    /// it not counted.
    pub(super) from: f64,
    pub(super) to: f64,
    /// Where it leaves the pen.
    pen: f64,
    /// An em of it along the baseline.
    pub(super) em: f64,
    says: Says,
    /// What it stands on.
    pub(super) on: Baseline,
}

impl Stood {
    /// The spacing after it.
    pub(super) fn spacing(&self) -> f64 {
        self.pen - self.to
    }

    fn middle(&self) -> f64 {
        (self.from + self.to) / 2.0
    }

    /// How far the middle of it is from standing over `other`.
    fn off(&self, other: &Stood) -> f64 {
        let middle = self.middle();
        (other.from - middle).max(middle - other.to).max(0.0)
    }
}

/// Glyphs drawn one after another along one baseline.
#[derive(Clone, Debug)]
pub(super) struct Stretch {
    pub(super) baseline: Baseline,
    /// In the order they stand, what is drawn over a letter after it in the order drawn.
    pub(super) glyphs: Vec<Stood>,
    /// Which of them are drawn over the letter before them: its marks, and what says
    /// nothing itself.
    rides: Vec<bool>,
}

/// A place along a baseline, to be put in order by.
#[derive(Clone, Copy, Debug)]
pub(super) struct Along(pub(super) f64);

impl Ord for Along {
    fn cmp(&self, other: &Along) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl PartialOrd for Along {
    fn partial_cmp(&self, other: &Along) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Along {
    fn eq(&self, other: &Along) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Along {}

/// A stretch being gathered.
struct Gathering {
    /// That of the largest of its glyphs, which what is raised or lowered stands
    /// off.
    baseline: Baseline,
    /// In the order drawn.
    glyphs: Vec<Stood>,
    /// What those that take up room take, by where each begins: where it ends. What says
    /// nothing is drawn over what says something and is not in its way.
    room: BTreeMap<Along, f64>,
    silent: BTreeMap<Along, f64>,
}

impl Gathering {
    fn begin(glyph: Stood) -> Gathering {
        let mut gathering = Gathering {
            baseline: glyph.on,
            glyphs: Vec::new(),
            room: BTreeMap::new(),
            silent: BTreeMap::new(),
        };
        gathering.take(glyph);
        gathering
    }

    /// Takes in `glyph`, wherever along the baseline it stands; not where it is on
    /// another line, or drawn over what stands there, as a line drawn twice is.
    fn take(&mut self, glyph: Stood) -> bool {
        if !self.baseline.holds(&glyph.on) {
            return false;
        }
        let room = match glyph.says {
            Says::Nothing => &mut self.silent,
            _ => &mut self.room,
        };
        if glyph.says != Says::Mark && glyph.to > glyph.from {
            // Into the one beside it by no more than half of either, as a kern
            // or a tight spacing has it.
            let clear = |(from, to): (f64, f64), (next, end): (f64, f64)| {
                to - next <= (to - from).min(end - next) / 2.0
            };
            let own = (glyph.from, glyph.to);
            let other = |(from, to): (&Along, &f64)| (from.0, *to);
            let before = room.range(..=Along(glyph.from)).next_back();
            let after = room.range(Along(glyph.from)..).next();
            if !before.is_none_or(|before| clear(other(before), own))
                || !after.is_none_or(|after| clear(own, other(after)))
            {
                return false;
            }
            room.insert(Along(glyph.from), glyph.to);
        }
        if glyph.on.tall > self.baseline.tall {
            self.baseline = glyph.on;
        }
        self.glyphs.push(glyph);
        true
    }

    fn end(self) -> Stretch {
        let glyphs = self.glyphs;
        // What says nothing is of the letter it is drawn over.
        let letters = glyphs.iter().enumerate();
        let letters = letters.filter(|(_, glyph)| glyph.says == Says::Letter);
        let mut letters: Vec<usize> = letters.map(|(at, _)| at).collect();
        crate::sort::by_key(&mut letters, |at| Along(glyphs[*at].from));
        let over = |glyph: &Stood| {
            let middle = glyph.middle();
            let begun = letters.partition_point(|at| glyphs[*at].from <= middle);
            let letter = *letters.get(begun.checked_sub(1)?)?;
            let is_over = glyph.says == Says::Nothing && middle <= glyphs[letter].to;
            is_over.then_some(letter)
        };
        let over: Vec<Option<usize>> = glyphs.iter().map(over).collect();
        let stands = |at: usize| glyphs[at].says != Says::Mark && over[at].is_none();
        // A mark is of the letter drawn before it or after it, whichever it
        // stands over or nearer to, as extraction has it: which of the two it is
        // written beside is the producer's habit.
        let mut after: Vec<Option<usize>> = Vec::with_capacity(glyphs.len());
        let mut next = None;
        for at in (0..glyphs.len()).rev() {
            after.push(next);
            next = if stands(at) { Some(at) } else { next };
        }
        after.reverse();
        let mut before = None;
        let mut order: Vec<(usize, usize)> = Vec::with_capacity(glyphs.len());
        for (at, (glyph, after)) in glyphs.iter().zip(after).enumerate() {
            let letter = match (over[at], before, after) {
                _ if stands(at) => at,
                (Some(letter), ..) => letter,
                (None, Some(before), Some(after)) => {
                    let (first, second): (&Stood, &Stood) = (&glyphs[before], &glyphs[after]);
                    let nearer = glyph.off(second) < glyph.off(first);
                    if nearer {
                        after
                    } else {
                        before
                    }
                }
                (None, one, other) => one.or(other).unwrap_or(at),
            };
            before = if stands(at) { Some(at) } else { before };
            order.push((letter, at));
        }
        crate::sort::by_key(&mut order, |(letter, at)| {
            (Along(glyphs[*letter].from), *letter, at != letter, *at)
        });
        Stretch {
            baseline: self.baseline,
            glyphs: order.iter().map(|(_, at)| glyphs[*at]).collect(),
            rides: order.iter().map(|(letter, at)| letter != at).collect(),
        }
    }
}

/// Every stretch of the runs `stream` shows, in the order drawn. A run whose
/// font it does not have, or whose operands were not all read, is in none.
pub(super) fn stretches(stream: &Stream<'_>) -> Vec<Stretch> {
    let mut out = Vec::new();
    let mut open: Option<Gathering> = None;
    for (index, object) in stream.read.objects.iter().enumerate() {
        let standing = standing(object, index, &stream.names, &object.state.matrix);
        for glyph in standing.unwrap_or_default() {
            let goes_on = open.as_mut().is_some_and(|open| open.take(glyph));
            if !goes_on {
                let ended = open.replace(Gathering::begin(glyph));
                out.extend(ended.map(Gathering::end));
            }
        }
    }
    out.extend(open.map(Gathering::end));
    out
}

/// How many of the lines nearest to a glyph's baseline, either side of it, are
/// asked to take the glyph in: a line drawn over itself a few times, as a bold one
/// may be.
const NEAREST_LINES: usize = 4;

/// The lines of one box, being gathered.
struct Lines {
    gathered: Vec<Gathering>,
    /// Which of them stands where across the box.
    places: BTreeSet<(Along, usize)>,
    /// The one last drawn on.
    last: usize,
    /// From where to where along them they go.
    room: (f64, f64),
}

impl Lines {
    fn begin(glyph: Stood) -> Lines {
        Lines {
            gathered: vec![Gathering::begin(glyph)],
            places: BTreeSet::from([(Along(glyph.on.across), 0)]),
            last: 0,
            room: (glyph.from, glyph.to),
        }
    }

    /// Takes in `glyph`, on a line there is or on one of its own; not where it is
    /// in another box.
    fn take(&mut self, glyph: Stood) -> bool {
        let line = if self.on(self.last, glyph) {
            Some(self.last)
        } else if self.is_elsewhere(&glyph) {
            return false;
        } else {
            let mut near = self.near(&glyph.on).into_iter();
            near.find(|line| self.on(*line, glyph))
        };
        self.last = line.unwrap_or_else(|| {
            let line = self.gathered.len();
            self.gathered.push(Gathering::begin(glyph));
            self.places.insert((Along(glyph.on.across), line));
            line
        });
        self.room = (self.room.0.min(glyph.from), self.room.1.max(glyph.to));
        true
    }

    /// Whether the line at `line` takes `glyph` in.
    fn on(&mut self, line: usize, glyph: Stood) -> bool {
        let Some(gathering) = self.gathered.get_mut(line) else {
            return false;
        };
        let was = gathering.baseline.across;
        let taken = gathering.take(glyph);
        let is = gathering.baseline.across;
        if is != was {
            self.places.remove(&(Along(was), line));
            self.places.insert((Along(is), line));
        }
        taken
    }

    /// Whether `glyph` goes on in another box: its text runs another way, or it is
    /// back above the lowest line and beside them all, as what goes on at the head
    /// of the next column is.
    fn is_elsewhere(&self, glyph: &Stood) -> bool {
        let lowest = self
            .places
            .first()
            .and_then(|(_, line)| self.gathered.get(*line));
        let Some(lowest) = lowest.map(|line| line.baseline) else {
            return false;
        };
        let above = glyph.on.across - lowest.across > lowest.give(&glyph.on);
        let beside = glyph.from - self.room.1 > glyph.em || self.room.0 - glyph.to > glyph.em;
        !lowest.is_along(&glyph.on) || (above && beside)
    }

    /// The lines nearest to `baseline`, the nearest first.
    fn near(&self, baseline: &Baseline) -> Vec<usize> {
        let at = (Along(baseline.across), usize::MAX);
        let under = self.places.range(..=at).rev().take(NEAREST_LINES);
        let over = self.places.range((Bound::Excluded(at), Bound::Unbounded));
        let mut near: Vec<(Along, usize)> = under
            .chain(over.take(NEAREST_LINES))
            .map(|(across, line)| (Along((across.0 - baseline.across).abs()), *line))
            .collect();
        crate::sort::ascending(&mut near);
        near.into_iter().map(|(_, line)| line).collect()
    }

    /// The lines, from the top of the box down.
    fn end(self) -> Vec<Stretch> {
        let mut lines: Vec<Stretch> = self.gathered.into_iter().map(Gathering::end).collect();
        crate::sort::by(&mut lines, |a, b| {
            b.baseline.across.total_cmp(&a.baseline.across)
        });
        lines
    }
}

/// `glyphs`, in the order they are to be read as far as anything says one, on the
/// lines they stand on, and those in the boxes that hold them.
pub(super) fn boxes(glyphs: impl IntoIterator<Item = Stood>) -> Vec<Vec<Stretch>> {
    let mut out: Vec<Vec<Stretch>> = Vec::new();
    let mut open: Option<Lines> = None;
    for glyph in glyphs {
        let goes_on = open.as_mut().is_some_and(|open| open.take(glyph));
        if !goes_on {
            let ended = open.replace(Lines::begin(glyph));
            out.extend(ended.map(Lines::end));
        }
    }
    out.extend(open.map(Lines::end));
    out
}

/// The glyphs `object` shows, a run at `index` of its stream whose names `names`
/// has, each where it stands and on what, in the space `matrix` takes a run to.
pub(super) fn standing(
    object: &Object,
    index: usize,
    names: &PageResources,
    matrix: &Matrix,
) -> Option<Vec<Stood>> {
    let ObjectKind::Text(run) = &object.kind else {
        return None;
    };
    let state = &object.state.graphics.text;
    let (font, _) = names.named_font(state.font.as_deref()?)?;
    let written = written(run, state, &font, names)?;
    let mut out = Vec::with_capacity(written.len());
    for (glyph, (written, shown)) in written.iter().zip(&run.glyphs).enumerate() {
        let (baseline, em) = Baseline::of(&written.from, matrix, state, run.vertical)?;
        let at = |text: &Matrix| {
            let placed = text.then(matrix);
            baseline.at((placed.e, placed.f))
        };
        let from = at(&written.from);
        // 9.7.4.3: a column's displacement is down, and so below nothing.
        let ems = shown.advance / state.size * if run.vertical { -1.0 } else { 1.0 };
        let stood = Stood {
            run: index,
            glyph,
            from,
            to: from + ems * em,
            pen: at(&written.to),
            em,
            says: Says::of(&shown.text),
            on: baseline,
        };
        let sound = [stood.from, stood.to, stood.pen];
        if !sound.iter().all(|number| number.is_finite()) {
            return None;
        }
        out.push(stood);
    }
    Some(out)
}

/// The marked-content sequences of a stream whose replacement text a reader
/// takes for what is drawn in them (14.9.4): of those one inside another, the
/// outermost.
pub(super) struct Stating<'s> {
    read: &'s StreamObjects,
    /// The one each scope stands in, itself or one around it.
    of: Vec<Option<usize>>,
    /// The first run of each, and how many glyphs all of them show.
    shown: BTreeMap<usize, (usize, usize)>,
}

impl<'s> Stating<'s> {
    pub(super) fn of(read: &'s StreamObjects) -> Stating<'s> {
        let mut of: Vec<Option<usize>> = Vec::with_capacity(read.scopes.len());
        for (index, scope) in read.scopes.iter().enumerate() {
            // A scope opens after the one around it.
            let around = scope.around.and_then(|around| of.get(around).copied());
            let props = scope.props.as_ref();
            let states = props.is_some_and(|props| props.actual_text.is_some());
            of.push(around.flatten().or(states.then_some(index)));
        }
        let mut stating = Stating {
            read,
            of,
            shown: BTreeMap::new(),
        };
        for (index, object) in read.objects.iter().enumerate() {
            if let (ObjectKind::Text(run), Some(scope)) = (&object.kind, stating.around(index)) {
                stating.shown.entry(scope).or_insert((index, 0)).1 += run.glyphs.len();
            }
        }
        stating
    }

    /// The one the object at `index` stands in.
    pub(super) fn around(&self, index: usize) -> Option<usize> {
        let scope = self.read.objects.get(index)?.scope?;
        self.of.get(scope).copied().flatten()
    }

    /// The first run of `scope`, how many glyphs its runs show, and what it
    /// states.
    pub(super) fn holds(&self, scope: usize) -> Option<(usize, usize, &'s str)> {
        let (first, glyphs) = *self.shown.get(&scope)?;
        Some((first, glyphs, self.text(scope)?))
    }

    /// What `scope` states.
    pub(super) fn text(&self, scope: usize) -> Option<&'s str> {
        let props = self.read.scopes.get(scope)?.props.as_ref()?;
        props.actual_text.as_deref()
    }
}

/// Whether text that has `c` may be drawn from right to left.
pub(super) fn turns(c: char) -> bool {
    use BidiClass as B;
    matches!(
        bidi_class(c),
        B::R | B::AL | B::AN | B::RLE | B::RLO | B::RLI
    )
}

/// Whether `text` is read from right to left where it stands by itself.
fn is_turned(text: &str) -> bool {
    let is_letter = |c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL);
    text.chars().any(is_letter)
}

/// A character of a stretch, or as many as are drawn as one.
#[derive(Clone, Debug)]
pub(super) struct Unit {
    /// Its glyphs, by their places in the stretch: none for a space that only
    /// stands between two ([`Stretch::line`]).
    pub(super) glyphs: Range<usize>,
    /// What it reads as.
    pub(super) text: String,
    /// The space between it and what reads before it, in ems, past where the pen
    /// was left: none where the two do not stand side by side.
    pub(super) gap: f64,
    /// The sequence that states a text it is in, by its index in the stream's scopes.
    pub(super) stated: Option<usize>,
    /// Whether that text is the unit's, of all that the sequence shows there: its glyphs
    /// do not have it between them.
    pub(super) is_one: bool,
}

impl Unit {
    /// Whether it is white space. A glyph that says nothing is not: something is
    /// drawn there.
    pub(super) fn is_blank(&self) -> bool {
        !self.text.is_empty() && self.text.chars().all(char::is_whitespace)
    }
}

/// What a stretch reads as.
#[derive(Clone, Debug)]
pub(super) struct Reading {
    /// In the order they read.
    pub(super) units: Vec<Unit>,
    /// Which way its paragraph goes.
    pub(super) direction: BaseDirection,
}

impl Reading {
    /// What it says.
    pub(super) fn text(&self) -> String {
        self.units.iter().map(|unit| &*unit.text).collect()
    }

    /// Whether it reads from right to left.
    pub(super) fn is_right_to_left(&self) -> bool {
        self.direction == BaseDirection::RightToLeft
    }
}

/// What a line is put in order by: a unit, or all those of a sequence that states a text,
/// which is read whole.
#[derive(Clone, Debug)]
struct Group {
    /// As they stand.
    units: Vec<Unit>,
    /// The place of each among them, in the order they read.
    order: Vec<usize>,
    /// What it stands there as.
    stands_as: String,
}

impl Group {
    fn one(unit: Unit) -> Group {
        let stands_as = match unit.is_one {
            true => Group::stated(&unit.text),
            false => unit.text.clone(),
        };
        Group {
            units: vec![unit],
            order: vec![0],
            stands_as,
        }
    }

    /// What `text` stands in a line as where a sequence states it, as extraction has it: its
    /// first letter, or U+FFFC, which goes neither way. A soft hyphen is the hyphen that is
    /// drawn for it.
    fn stated(text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        if text.chars().eq([SOFT_HYPHEN]) {
            return "-".to_owned();
        }
        let ways = [BidiClass::L, BidiClass::R, BidiClass::AL];
        let letter = text.chars().find(|c| ways.contains(&bidi_class(*c)));
        letter.unwrap_or('\u{FFFC}').to_string()
    }

    fn says(&self) -> bool {
        self.units.iter().any(|unit| !unit.text.is_empty())
    }
}

/// What a stretch shows, as it stands.
#[derive(Clone, Debug)]
pub(super) struct Visual {
    groups: Vec<Group>,
    vertical: bool,
    /// Which way a paragraph goes that has the text stated for all of it drawn as it
    /// stands, where one that goes the other way does not.
    goes: Option<BaseDirection>,
}

impl Visual {
    /// Whether any of it may be drawn from right to left.
    pub(super) fn turns(&self) -> bool {
        let units = self.groups.iter().flat_map(|group| &group.units);
        !self.vertical && units.flat_map(|unit| unit.text.chars()).any(turns)
    }

    /// What it is put in order by, as it stands.
    pub(super) fn texts(&self) -> Vec<&str> {
        let groups = self.groups.iter();
        groups.map(|group| &*group.stands_as).collect()
    }

    /// Which of them, as it stands, are not white space at the side a line of a paragraph
    /// that goes `direction` ends on: that is what it ends in, whichever way the text before
    /// it goes (UAX #9, L1).
    pub(super) fn before_the_end(&self, direction: BaseDirection) -> Range<usize> {
        let is_blank = |group: &&Group| group.units.iter().all(Unit::is_blank);
        let all = self.groups.len();
        match direction == BaseDirection::RightToLeft && !self.vertical {
            true => self.groups.iter().take_while(is_blank).count()..all,
            false => 0..all - self.groups.iter().rev().take_while(is_blank).count(),
        }
    }

    /// What it says in `order`.
    pub(super) fn says(&self, order: &[usize]) -> String {
        let groups = order.iter().filter_map(|at| self.groups.get(*at));
        let units = groups.flat_map(|group| {
            let order = group.order.iter();
            order.filter_map(|at| group.units.get(*at))
        });
        units.map(|unit| &*unit.text).collect()
    }

    /// The order it reads in as a paragraph by itself, and which way that goes.
    fn by_itself(&self) -> (Vec<usize>, BaseDirection) {
        if !self.turns() {
            let as_it_stands = (0..self.groups.len()).collect();
            return (as_it_stands, BaseDirection::LeftToRight);
        }
        let reading = drawn_reading(&self.texts());
        (reading.order, self.goes.unwrap_or(reading.direction))
    }

    /// The order it reads in as all of a paragraph that goes `direction`.
    pub(super) fn order(&self, direction: BaseDirection) -> Vec<usize> {
        if self.vertical || (direction == BaseDirection::LeftToRight && !self.turns()) {
            return (0..self.groups.len()).collect();
        }
        let of = self.before_the_end(direction);
        let texts = self.texts();
        let order = logical_order(texts.get(of.clone()).unwrap_or_default(), direction);
        self.with_the_end(&of, &order, direction)
    }

    /// `order`, one of those at `of` by where each is among these, with what the line ends
    /// in after them.
    pub(super) fn with_the_end(
        &self,
        of: &Range<usize>,
        order: &[usize],
        direction: BaseDirection,
    ) -> Vec<usize> {
        let order = order.iter().map(|at| of.start + at);
        match direction {
            BaseDirection::RightToLeft => order.chain((0..of.start).rev()).collect(),
            _ => order.chain(of.end..self.groups.len()).collect(),
        }
    }

    /// Which way the paragraph it is a line of goes, as far as it says so itself, which
    /// reads as `reading` alone: nothing where no letter of it goes that way.
    pub(super) fn leans(&self, reading: &Reading) -> Option<BaseDirection> {
        let has_letter = || holds_letter_of(&reading.text(), reading.direction);
        let alone = || has_letter().then_some(reading.direction);
        self.goes.or_else(alone).filter(|_| !self.vertical)
    }
}

impl Stretch {
    /// The glyphs of `object`, a run at `index` of its stream whose names `names` has;
    /// `None` where they do not all stand along one baseline, or where that is not
    /// known.
    pub(super) fn of_run(object: &Object, index: usize, names: &PageResources) -> Option<Stretch> {
        let mut glyphs = standing(object, index, names, &object.state.matrix)?.into_iter();
        let mut gathering = Gathering::begin(glyphs.next()?);
        glyphs
            .all(|glyph| gathering.take(glyph))
            .then(|| gathering.end())
    }

    /// What the glyphs, of the stream `read`, read as by themselves, and which way their
    /// paragraph goes.
    pub(super) fn reads_as(&self, read: &StreamObjects) -> (String, BaseDirection) {
        let units = self.units(read, 0..self.glyphs.len(), None).into_iter();
        let reading = self.by_itself(&self.drawn(units.map(Group::one).collect(), None));
        (reading.text(), reading.direction)
    }

    /// How far on from where the glyph numbered `glyph` of a run is placed the first of
    /// all begins, and how far on the last of them ends, in ems of that.
    pub(super) fn room_from(&self, glyph: usize) -> Option<(f64, f64)> {
        let first = self.glyphs.iter().find(|stood| stood.glyph == glyph)?;
        let from = self.glyphs.iter().map(|glyph| glyph.from);
        let to = self.glyphs.iter().map(|glyph| glyph.to);
        let ems = |place: f64| (place - first.from) / first.em;
        Some((ems(from.reduce(f64::min)?), ems(to.reduce(f64::max)?)))
    }

    /// What the stretch reads as by itself, `stating` the sequences of its stream that
    /// state a text.
    pub(super) fn reading(&self, stating: &Stating<'_>) -> Reading {
        let (groups, goes) = self.groups(stating, &BTreeMap::new(), &|groups| groups);
        self.by_itself(&self.drawn(groups, goes))
    }

    /// What the stretch shows as a line, as extraction reads one, `names` the names of its
    /// stream: a space stands where two glyphs that say something do apart, what is drawn
    /// between them that says nothing itself being of a word with them; and the sequences in
    /// `given` read as they have it.
    pub(super) fn line(
        &self,
        stating: &Stating<'_>,
        names: &PageResources,
        given: &BTreeMap<usize, &str>,
    ) -> Visual {
        // What a sequence has said on a line before is said all the same.
        let went_before = |unit: &Unit| {
            let given = unit.stated.filter(|scope| given.contains_key(scope));
            let text = given.and_then(|scope| stating.text(scope));
            text.is_some_and(|text| !text.is_empty())
        };
        let seen = |unit: &Unit| {
            let glyphs = self.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
            let mut glyphs = glyphs.iter();
            glyphs.any(|glyph| is_seen(glyph, stating.read, names))
        };
        let spaced = |groups| self.spaced(groups, &went_before, &seen);
        let (groups, goes) = self.groups(stating, given, &spaced);
        self.drawn(spaced(groups), goes)
    }

    /// What it reads as as a paragraph by itself, which shows `drawn`.
    pub(super) fn by_itself(&self, drawn: &Visual) -> Reading {
        let (order, direction) = drawn.by_itself();
        self.read(drawn, &order, direction)
    }

    /// What `drawn`, which the stretch shows, reads as in `order`, a line of a paragraph that
    /// goes `direction`.
    pub(super) fn read(
        &self,
        drawn: &Visual,
        order: &[usize],
        direction: BaseDirection,
    ) -> Reading {
        let groups = order.iter().filter_map(|at| drawn.groups.get(*at));
        let units = groups.flat_map(|group| {
            let order = group.order.iter();
            order.filter_map(|at| group.units.get(*at))
        });
        let mut read: Vec<Unit> = Vec::new();
        for unit in units {
            let gap = read.last().map_or(0.0, |before| {
                if before.glyphs.end == unit.glyphs.start {
                    self.gap(before, unit)
                } else if unit.glyphs.end == before.glyphs.start {
                    self.gap(unit, before)
                } else {
                    0.0
                }
            });
            read.push(Unit {
                gap,
                ..unit.clone()
            });
        }
        Reading {
            units: read,
            direction,
        }
    }

    fn drawn(&self, groups: Vec<Group>, goes: Option<BaseDirection>) -> Visual {
        Visual {
            groups,
            vertical: self.baseline.vertical,
            goes,
        }
    }

    /// What it is put in order by, as it stands: what a sequence of `given` shows reads as
    /// that has it, and what another shows that states a text as that text, `spaced` putting
    /// the spaces in between its glyphs. And which way the paragraph goes, where a text
    /// stated for all of the line says so.
    fn groups(
        &self,
        stating: &Stating<'_>,
        given: &BTreeMap<usize, &str>,
        spaced: &dyn Fn(Vec<Group>) -> Vec<Group>,
    ) -> (Vec<Group>, Option<BaseDirection>) {
        let mut groups: Vec<Group> = Vec::new();
        let mut goes = None;
        let mut at = 0;
        while let Some(first) = self.glyphs.get(at) {
            let stated = stating.around(first.run);
            let other = |glyph: &Stood| stating.around(glyph.run) != stated;
            let end = self.glyphs[at..].iter().position(other);
            let end = end.map_or(self.glyphs.len(), |length| at + length);
            let units = self.units(stating.read, at..end, stated).into_iter();
            let mut own = spaced(units.map(Group::one).collect());
            let of = stated.and_then(|scope| given.get(&scope).copied());
            let one = |text: &str| Unit {
                glyphs: at..end,
                text: text.to_owned(),
                gap: 0.0,
                stated,
                is_one: true,
            };
            let states = stated.and_then(|scope| stating.holds(scope));
            match (of, states.filter(|(_, glyphs, _)| *glyphs == end - at)) {
                (Some(text), _) => groups.push(Group::one(one(text))),
                (None, Some((_, _, text))) => {
                    // One text for all its glyphs, unless they have it between them.
                    let at_edge = [at == 0, end == self.glyphs.len()];
                    // Nothing else says that a column begins or ends in white space.
                    let at_edge = at_edge.map(|at_edge| at_edge && !self.baseline.vertical);
                    let (group, turned) = self.stated(own, text, at_edge);
                    groups.push(group.unwrap_or_else(|| Group::one(one(text))));
                    goes = goes.or(turned);
                }
                (None, None) => groups.append(&mut own),
            }
            at = end;
        }
        let saying = groups.iter().filter(|group| group.says()).count();
        (groups, goes.filter(|_| saying == 1))
    }

    /// `own`, all that a sequence shows and as it stands, by what each glyph has of `text`,
    /// which that states: as the paragraph draws it that goes one way or the other, or else
    /// where it comes to the text in the order it reads. And which way it goes that alone
    /// does. `at_edge` says of either end whether nothing stands beside it.
    fn stated(
        &self,
        own: Vec<Group>,
        text: &str,
        at_edge: [bool; 2],
    ) -> (Option<Group>, Option<BaseDirection>) {
        use BaseDirection as Way;
        let drawn = self.drawn(own, None);
        let units = drawn.groups.iter().flat_map(|group| group.units.clone());
        let units: Vec<Unit> = units.collect();
        let turned = !drawn.vertical && (drawn.turns() || text.chars().any(turns));
        let as_drawn = |way: Way| {
            let way = (!drawn.vertical).then_some(way);
            shared(&units, text, way, at_edge)
        };
        let left = as_drawn(Way::LeftToRight);
        let right = turned.then(|| as_drawn(Way::RightToLeft)).flatten();
        let misses = [&left, &right].map(|way| way.as_ref().map(|way| way.misses));
        let (found, goes) = match misses {
            [Some(a), Some(b)] if a == b => (left, None),
            [Some(a), Some(b)] if a > b => (right, Some(Way::RightToLeft)),
            [Some(_), None] | [Some(_), Some(_)] => (left, turned.then_some(Way::LeftToRight)),
            [None, _] => (right, Some(Way::RightToLeft)),
        };
        let stands_as = Group::stated(text);
        if let Some(found) = found {
            let group = Group {
                units: found.units,
                order: found.order,
                stands_as,
            };
            return (Some(group), goes);
        }
        let (order, _) = drawn.by_itself();
        let own = order.iter().filter_map(|at| units.get(*at));
        let is_same = own.map(|unit| &*unit.text).collect::<String>() == text;
        let group = is_same.then_some(Group {
            units,
            order,
            stands_as,
        });
        (group, None)
    }

    /// `groups`, as they stand, with a space where two that say something stand apart;
    /// `went_before` says of what says nothing there whether it does all the same, and
    /// `seen` whether anything is drawn by it. What stands apart in a column fills it, and
    /// says nothing by that.
    fn spaced(
        &self,
        groups: Vec<Group>,
        went_before: &dyn Fn(&Unit) -> bool,
        seen: &dyn Fn(&Unit) -> bool,
    ) -> Vec<Group> {
        if self.baseline.vertical {
            return groups;
        }
        let says = |unit: &Unit| !unit.text.is_empty() || went_before(unit);
        // Whether the text of `unit` has white space on its left side, or on its right.
        let blank = |unit: &Unit, is_left: bool| match is_left == is_turned(&unit.text) {
            true => unit.text.ends_with(char::is_whitespace),
            false => unit.text.starts_with(char::is_whitespace),
        };
        // Before the first of each group that says something, where a space stands there.
        let mut spaces: Vec<Option<usize>> = Vec::with_capacity(groups.len());
        let mut said: Option<&Unit> = None;
        let mut silent: Vec<&Unit> = Vec::new();
        for group in &groups {
            let mut space = None;
            let mut is_first = true;
            for unit in &group.units {
                if !says(unit) {
                    silent.push(unit);
                    continue;
                }
                let before = said.replace(unit).filter(|_| is_first);
                let parted = before.is_some_and(|before| {
                    let blank = blank(before, false) || blank(unit, true);
                    let between = silent.iter().copied().filter(|unit| seen(unit));
                    !blank && self.is_parted(before, between, unit)
                });
                space = space.or(parted.then_some(unit.glyphs.start));
                is_first = false;
                silent.clear();
            }
            spaces.push(space);
        }
        let mut out: Vec<Group> = Vec::with_capacity(groups.len());
        for (group, space) in groups.into_iter().zip(spaces) {
            out.extend(space.map(|at| {
                Group::one(Unit {
                    glyphs: at..at,
                    text: " ".to_owned(),
                    gap: 0.0,
                    stated: None,
                    is_one: false,
                })
            }));
            out.push(group);
        }
        out
    }

    /// The glyphs at `places` as units in the sequence `stated`, in the order
    /// they stand: each by itself, and what is drawn over a letter with that.
    fn units(
        &self,
        read: &StreamObjects,
        places: Range<usize>,
        stated: Option<usize>,
    ) -> Vec<Unit> {
        let mut units: Vec<Unit> = Vec::new();
        for place in places {
            let glyph = &self.glyphs[place];
            let text = match read.objects.get(glyph.run).map(|object| &object.kind) {
                Some(ObjectKind::Text(run)) => {
                    run.glyphs.get(glyph.glyph).map(|glyph| &*glyph.text)
                }
                _ => None,
            };
            let text = text.unwrap_or_default();
            match units.last_mut().filter(|_| self.rides[place]) {
                Some(unit) => {
                    unit.glyphs.end = place + 1;
                    unit.text.push_str(text);
                }
                None => units.push(Unit {
                    glyphs: place..place + 1,
                    text: text.to_owned(),
                    gap: 0.0,
                    stated,
                    is_one: false,
                }),
            }
        }
        units
    }

    /// Its glyphs but for what is drawn over them, each by its place, in the order they
    /// stand.
    pub(super) fn letters(&self) -> impl Iterator<Item = (usize, &Stood)> {
        let glyphs = self.glyphs.iter().zip(&self.rides).enumerate();
        glyphs.filter_map(|(place, (glyph, rides))| (!rides).then_some((place, glyph)))
    }

    /// The glyph of `unit` whose style it has: of several the letter, and not a dot of it
    /// that is raised off the line, by what each says or else by which is the widest.
    pub(super) fn letter(&self, unit: &Unit) -> Option<&Stood> {
        let glyphs = self.glyphs.get(unit.glyphs.clone())?.iter();
        let says = |glyph: &Stood| glyph.says == Says::Letter;
        glyphs.reduce(|a, b| {
            let wider = b.to - b.from > a.to - a.from;
            match (says(a), says(b)) {
                (true, false) => a,
                (false, true) => b,
                _ if wider => b,
                _ => a,
            }
        })
    }

    /// The first and the last of the glyphs of `unit` that say something, as they read.
    pub(super) fn saying(&self, unit: &Unit) -> Option<(&Stood, &Stood)> {
        let says = self.reads(unit).into_iter();
        let mut says = says.filter(|glyph| glyph.says != Says::Nothing);
        let first = says.next()?;
        Some((first, says.next_back().unwrap_or(first)))
    }

    /// The glyphs at `places` alone, on the baseline of the largest of them.
    pub(super) fn part(&self, places: Range<usize>) -> Option<Stretch> {
        let glyphs = self.glyphs.get(places.clone())?;
        let larger = |a: Baseline, b: Baseline| if b.tall > a.tall { b } else { a };
        Some(Stretch {
            baseline: glyphs.iter().map(|glyph| glyph.on).reduce(larger)?,
            glyphs: glyphs.to_vec(),
            rides: self.rides.get(places)?.to_vec(),
        })
    }

    /// The glyphs of `unit` in the order they read: each letter before what is drawn over
    /// it, and what reads from the right from its end.
    pub(super) fn reads(&self, unit: &Unit) -> Vec<&Stood> {
        let glyphs = self.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
        if self.baseline.vertical || !is_turned(&unit.text) {
            return glyphs.iter().collect();
        }
        let rides = self.rides.get(unit.glyphs.clone()).unwrap_or_default();
        let mut out = Vec::with_capacity(glyphs.len());
        let mut over = Vec::new();
        for (glyph, rides) in glyphs.iter().zip(rides).rev() {
            if *rides {
                over.push(glyph);
            } else {
                out.push(glyph);
                out.append(&mut over);
            }
        }
        out.append(&mut over);
        out
    }

    /// From where to where along the baseline `unit` stands, what is drawn over its
    /// letters apart.
    pub(super) fn room(&self, unit: &Unit) -> (f64, f64) {
        let glyphs = self.glyphs.iter().zip(&self.rides).skip(unit.glyphs.start);
        let letters = glyphs.take(unit.glyphs.len()).filter(|(_, rides)| !**rides);
        let none = (f64::INFINITY, f64::NEG_INFINITY);
        letters.fold(none, |(from, to), (glyph, _)| {
            let ends = (glyph.from.min(glyph.to), glyph.from.max(glyph.to));
            (from.min(ends.0), to.max(ends.1))
        })
    }

    /// Whether white space is all that `unit` shows, whatever a sequence states for it.
    pub(super) fn shows_blank(&self, unit: &Unit) -> bool {
        let glyphs = self.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
        !glyphs.is_empty() && glyphs.iter().all(|glyph| glyph.says == Says::Space)
    }

    /// The same of `unit`, the last of a line of a paragraph that goes `goes`, without the
    /// white space it ends in, which one text stated for all of it may hold.
    pub(super) fn room_at_end(&self, unit: &Unit, goes: BaseDirection) -> (f64, f64) {
        let glyphs = self.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
        let is_blank = |glyph: &&Stood| glyph.says == Says::Space;
        let is_left = goes == BaseDirection::RightToLeft && !self.baseline.vertical;
        let blank = match is_left {
            true => glyphs.iter().take_while(is_blank).count(),
            false => glyphs.iter().rev().take_while(is_blank).count(),
        };
        let Range { start, end } = unit.glyphs.clone();
        self.room(&Unit {
            glyphs: match (blank < glyphs.len(), is_left) {
                (false, _) => start..end,
                (true, true) => start + blank..end,
                (true, false) => start..end - blank,
            },
            ..unit.clone()
        })
    }

    /// The space between two units that stand side by side, in ems.
    fn gap(&self, before: &Unit, after: &Unit) -> f64 {
        if before.glyphs.is_empty() || after.glyphs.is_empty() {
            return 0.0;
        }
        let ((_, end, em), (begin, _, other)) = (self.reach(before), self.reach(after));
        (begin - end) / em.max(other)
    }

    /// Whether a reader sees a space somewhere from `before` to `after`, `between` them
    /// what is drawn there, as it stands.
    fn is_parted<'u>(
        &self,
        before: &'u Unit,
        between: impl Iterator<Item = &'u Unit>,
        after: &'u Unit,
    ) -> bool {
        if self.gap(before, after) <= INSERTED_SPACE_GAP {
            return false;
        }
        let ((_, mut end, em), (_, _, other)) = (self.reach(before), self.reach(after));
        let space = INSERTED_SPACE_GAP * em.max(other);
        between.chain([after]).any(|unit| {
            let (begin, to, _) = self.reach(unit);
            let parted = begin - end > space;
            end = end.max(to);
            parted
        })
    }

    /// Where `unit` begins along the baseline and where it leaves the pen, and an em of it.
    fn reach(&self, unit: &Unit) -> (f64, f64, f64) {
        let glyphs = self.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
        let none = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
        glyphs.iter().fold(none, |(begin, end, em), glyph| {
            let to = glyph.pen.max(glyph.to);
            (begin.min(glyph.from), end.max(to), glyph.em.max(em))
        })
    }
}

/// Whether anything is known to be drawn by `glyph`, of the stream `read` whose names
/// `names` has. What says nothing and draws nothing is a space, as far as a reader sees.
fn is_seen(glyph: &Stood, read: &StreamObjects, names: &PageResources) -> bool {
    let object = read.objects.get(glyph.run);
    let shown = object.and_then(|object| match &object.kind {
        ObjectKind::Text(run) => {
            let font = object.state.graphics.text.font.as_deref()?;
            Some((font, run.glyphs.get(glyph.glyph)?.code))
        }
        _ => None,
    });
    shown.is_some_and(|(font, code)| {
        FontSource::glyph_ink(names, font, code).is_some() || names.procedure(font, code).is_some()
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::scope::ReadScope;
    use super::super::PageObjects;
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::{Document, DocumentBuilder};

    /// A length is what the four operations and the root of the standard come to, to the last
    /// bit, and not what a library makes of it.
    #[test]
    fn a_length_is_alike_on_every_target() {
        let length = |x: f64, y: f64| length((x, y)).to_bits();
        assert_eq!(length(0.01, 0.18), 0x3FC7_1355_D04D_E190);
        assert_eq!(length(0.01, 0.39), 0x3FD8_F7DC_33F2_FF58);
        assert_eq!(length(0.0, -0.1), 0.1f64.to_bits());
    }

    /// Page 0 of a document that draws `drawn`, `/F1` Helvetica, whose widths a
    /// reader has with no program (9.6.2.2), and `/F2` two Hebrew letters, alef
    /// and bet by the codes `a` and `b`, 0.6 of an em wide, with three points of
    /// no width by `c`, `d` and `e`, and two pictures that stand for nothing by `f`, of
    /// no width, and `g`, 0.3 of an em wide.
    fn page(drawn: &str) -> PageObjects {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_base_font(b"F1", b"Helvetica"));
        let letters = ["uni05D0", "uni05D1", "uni05B8", "uni05BC", "uni05C1"];
        let names = [&letters[..], &["picture.one", "picture.two"]].concat();
        let widths = [600, 600, 0, 0, 0, 0, 300];
        assert!(builder.add_named_font(b"F2", b"Helvetica", b'a', &names, &widths));
        builder.add_page(600.0, 600.0, |page| page.raw(drawn.as_bytes()));
        let document = authored(drawn, builder.finish());
        super::super::read(&document.editor(), 0).expect("the page reads")
    }

    fn content(page: &PageObjects) -> Stream<'_> {
        let names = ReadScope::of_page(&page.source, None);
        Stream::of_page(&page.source, Rc::new(names))
    }

    /// What each stretch of `drawn` reads as, a space where one stands or a
    /// reader sees one.
    fn reads(drawn: &str) -> Vec<String> {
        let page = page(drawn);
        let content = content(&page);
        let stating = Stating::of(content.read);
        let says = |stretch: &Stretch| {
            let mut out = String::new();
            for unit in stretch.reading(&stating).units {
                if unit.gap > 0.15 {
                    out.push(' ');
                }
                out.push_str(&unit.text);
            }
            out
        };
        stretches(&content).iter().map(says).collect()
    }

    /// What the one stretch of `drawn` reads as, unit by unit: the text of each, how
    /// many glyphs show it and whether a sequence states it.
    fn units(drawn: &str) -> Vec<(String, usize, bool)> {
        let page = page(drawn);
        let content = content(&page);
        let [stretch] = &stretches(&content)[..] else {
            panic!("one line");
        };
        let reading = stretch.reading(&Stating::of(content.read));
        let units = reading.units.into_iter();
        units
            .map(|unit| (unit.text, unit.glyphs.len(), unit.stated.is_some()))
            .collect()
    }

    /// **Every glyph is written where the interpreter shows it**: whatever
    /// operator shows it and whatever moves the pen, each is the code the string
    /// has at the bytes given, placed where the interpreter placed it, and the pen
    /// ends where it did.
    #[test]
    fn a_glyph_is_written_where_it_is_shown() {
        let states = [
            "",
            "0.3 Tc 1.7 Tw",
            "137 Tz 2 Tc -3 Tw 4 Ts",
            "0.6 0.8 -0.8 0.6 100 100 Tm 91 Tz 0.1 Tc",
        ];
        let shows = [
            "(a b) Tj",
            "[-70 (a ) 33.3 -12 (b) (c d) 41] TJ",
            "(a b) '",
            "0.9 0.4 (a b) \"",
        ];
        let mut checked = 0;
        for state in states {
            for show in shows {
                let page = page(&format!("BT /F1 13 Tf 14 TL {state} {show} (on) Tj ET"));
                let content = content(&page);
                for object in &content.read.objects {
                    let ObjectKind::Text(run) = &object.kind else {
                        panic!("only text is drawn");
                    };
                    let text = &object.state.graphics.text;
                    let (font, _) = content.names.named_font(b"F1").expect("the font");
                    let written = written(run, text, &font, &content.names);
                    let written = written.expect("it is read as shown");
                    assert_eq!(written.len(), run.glyphs.len(), "{state} {show}");
                    for (written, glyph) in written.iter().zip(&run.glyphs) {
                        let Token::String(bytes) = &run.shown().1[written.string] else {
                            panic!("a glyph is shown by a string");
                        };
                        assert_eq!(bytes[written.bytes.clone()], [glyph.code as u8]);
                        // 9.4.4: the glyph's own transform is the pen's.
                        let pen = written.from.then(&object.state.matrix);
                        let placed = &glyph.transform;
                        let rise = text.rise;
                        let at = (pen.c * rise + pen.e, pen.d * rise + pen.f);
                        assert!((placed.e - at.0).abs() < 1e-9 && (placed.f - at.1).abs() < 1e-9);
                        checked += 1;
                    }
                }
            }
        }
        // `on` after each of them.
        assert_eq!(checked, 4 * (3 + 6 + 3 + 3 + 4 * 2));
    }

    /// **A code its font has no procedure for moves the pen as the interpreter moves it past
    /// one**, to the last bit, in a run of glyphs that procedures draw (9.6.5): the two take
    /// the horizontal scaling into the advance and the spacing in another order.
    #[test]
    fn a_code_without_a_procedure_is_written_where_it_is_shown() {
        let states = [
            "10 91 0.3",
            "10 103 0.6",
            "10 137 2",
            "13 137 0.1",
            "8 80 0.3",
        ];
        for state in states {
            let [size, scaled, spaced] =
                <[&str; 3]>::try_from(state.split(' ').collect::<Vec<_>>()).expect("three numbers");
            let content = format!(
                "BT /F0 {size} Tf {scaled} Tz {spaced} Tc 7 9 Td (abab) Tj [(b) 40 (ba)] TJ ET"
            );
            let file = format!(
                "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                 2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 99 99] >>\n\
                 endobj\n\
                 3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R \
                 /Resources << /Font << /F0 5 0 R >> >> >>\nendobj\n\
                 4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
                 5 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
                 /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 6 0 R >> \
                 /Encoding << /Differences [97 /a /b] >> /FirstChar 97 /LastChar 98 \
                 /Widths [500 500] >>\nendobj\n\
                 6 0 obj\n<< /Length 24 >>\nstream\n500 0 d0 0 0 400 700 re f\nendstream\n\
                 endobj\ntrailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
                content.len()
            );
            let document = Document::open(file.into_bytes()).expect("it opens");
            let page = super::super::read(&document.editor(), 0).expect("the page reads");
            let content = self::content(&page);
            let runs = content.read.objects.iter();
            let read = runs.map(|object| match &object.kind {
                ObjectKind::Text(run) => {
                    let text = &object.state.graphics.text;
                    let (font, _) = content.names.named_font(b"F0").expect("the font");
                    written(run, text, &font, &content.names).map(|written| written.len())
                }
                _ => None,
            });
            assert_eq!(read.collect::<Vec<_>>(), [Some(4), Some(3)], "{state}");
        }
    }

    /// Text goes on along its baseline whatever runs show it, wherever each
    /// begins and however far apart they stand, and is another stretch on
    /// another line, turned, or drawn again over itself.
    #[test]
    fn a_stretch_is_what_stands_on_one_baseline() {
        let line = |x: f64, y: f64, text: &str| format!("BT /F1 10 Tf {x} {y} Td ({text}) Tj ET ");
        assert_eq!(
            reads("BT /F1 10 Tf 20 50 Td (One ) Tj 1.2 0 0 1.2 41.68 50 Tm (two) Tj ET"),
            ["One two"]
        );
        // The second before the first, as a page drawn out of order has it, and
        // one between two that are there.
        let drawn = |places: &[(f64, &str)]| -> String {
            places
                .iter()
                .map(|(x, text)| line(*x, 50.0, text))
                .collect()
        };
        assert_eq!(reads(&drawn(&[(90.0, "two"), (20.0, "one")])), ["one two"]);
        assert_eq!(
            reads(&drawn(&[
                (20.0, "one"),
                (160.0, "three"),
                (90.0, "two"),
                (230.0, "four")
            ])),
            ["one two three four"]
        );
        assert_eq!(
            reads(&[line(20.0, 50.0, "a"), line(20.0, 20.0, "b")].concat()),
            ["a", "b"]
        );
        // A superscript is on the line it is raised from.
        assert_eq!(
            reads("BT /F1 10 Tf 20 50 Td (x) Tj 4 Ts /F1 6 Tf (2) Tj ET"),
            ["x2"]
        );
        let twice = [line(20.0, 50.0, "bold"), line(20.2, 50.0, "bold")].concat();
        assert_eq!(reads(&twice), ["bold", "bold"]);
        let turned = "BT /F1 10 Tf 20 50 Td (a) Tj 0 1 -1 0 30 50 Tm (up) Tj ET";
        assert_eq!(reads(turned), ["a", "up"]);
        // Overlapping by a kern, or by a tight spacing, it goes on.
        assert_eq!(
            reads("BT /F1 10 Tf -2 Tc 20 50 Td [(AV) 90 (A)] TJ ET"),
            ["AVA"]
        );
    }

    /// A mark is read after the letter it stands over, whichever of them is drawn
    /// first and whichever way the line is drawn, and takes no room of its own.
    #[test]
    fn a_mark_is_read_after_its_letter() {
        // Alef with a point, bet with two, as they read; drawn from the left, bet
        // first: each point before its letter, after it, and the letters from the
        // right.
        let word = "\u{5D0}\u{5B8}\u{5D1}\u{5BC}\u{5C1}";
        let shows = [
            "[-300 (d) 100 (e) 200 (b) -300 (c) 300 (a)] TJ",
            "[(b) 300 (de) -300 (a) 300 (c)] TJ",
            "[-600 (a) 300 (c) 900 (b) 300 (de)] TJ",
        ];
        for show in shows {
            assert_eq!(
                reads(&format!("BT /F2 10 Tf 20 50 Td {show} ET")),
                [word],
                "{show}"
            );
        }
    }

    /// What stands for nothing itself is of the letter it is drawn over, whichever of the
    /// two is drawn first and whatever its width, and parts no word; beside the letters
    /// it is by itself.
    #[test]
    fn what_says_nothing_is_of_the_letter_it_is_drawn_over() {
        for (show, of) in [
            ("[(b) 300 (f) -300 (a)] TJ", [1, 2]),
            ("[-300 (f) 300 (b) (a)] TJ", [1, 2]),
            ("[(b) 450 (g) -150 (a)] TJ", [1, 2]),
            ("[(b) -150 (g) 450 (a) 300 (f)] TJ", [3, 1]),
        ] {
            let drawn = format!("BT /F2 10 Tf 20 50 Td {show} ET");
            assert_eq!(reads(&drawn), ["\u{5D0}\u{5D1}"], "{show}");
            let units = units(&drawn);
            assert_eq!([0, 1].map(|at: usize| units[at].1), of, "{show}");
        }
        let beside = units("BT /F2 10 Tf 20 50 Td (bga) Tj ET");
        let texts: Vec<&str> = beside.iter().map(|(text, ..)| &**text).collect();
        assert_eq!(texts, ["\u{5D0}", "", "\u{5D1}"]);
    }

    /// What a sequence states is one unit of all that is shown in it, and its
    /// glyphs are their own where they say the same.
    #[test]
    fn a_stated_text_is_one_unit() {
        let one = |text: &str, stated| (text.to_string(), 1, stated);
        assert_eq!(
            units("BT /F1 10 Tf 20 50 Td (a) Tj /Span <</ActualText (fi)>> BDC (xyz) Tj EMC ET"),
            [one("a", false), ("fi".to_string(), 3, true)]
        );
        assert_eq!(
            units("BT /F1 10 Tf 20 50 Td /Span <</ActualText (ab)>> BDC (a) Tj (b) Tj EMC ET"),
            [one("a", true), one("b", true)]
        );
        // The outermost says.
        assert_eq!(
            units(
                "BT /F1 10 Tf 20 50 Td /Span <</ActualText (one)>> BDC (a) Tj \
                 /Span <</ActualText (two)>> BDC (b) Tj EMC EMC ET"
            ),
            [("one".to_string(), 2, true)]
        );
    }
}
