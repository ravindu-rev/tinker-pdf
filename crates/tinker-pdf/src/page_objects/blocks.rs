//! Text no element of a structure tree has as a paragraph, in the paragraphs its
//! lines show (`docs/design/text-editing.md`, "What a paragraph is"): the blocks
//! of the region segmentation, cut where a column goes down between two parts of
//! their lines, and divided where one paragraph ends and another begins.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use tinker_pdf_content::objects::{ObjectKind as Drawn, StreamObjects};
use tinker_pdf_content::text::FLUSH_EMS;
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_unicode::uax14::{opportunities, Tailoring};

use super::edges::{alignment, both, by_itself, middle, Edges, KERNED_EMS};
use super::paragraph::{ideographic, Placed, Whose};
use super::readings::goes;
use super::stretch::{boxes, length, standing, Along, Reading, Stating, Stood, Stretch, Visual};
use super::ObjectKind;
use crate::resources::PageResources;
use crate::{Alignment, Quad};

/// The space between two words where a line has none to say how wide one is, in ems.
const WORD_SPACE: f64 = 0.25;

/// How much wider than a word space one between two columns is at the least, in ems.
const COLUMN_GAP: f64 = 0.25;

/// How much wider a space is that parts two columns where no line beside it says
/// whether it does, in ems: wider than all but a line stretched far has.
const WIDE_GAP: f64 = 0.75;

/// How much wider a space is that parts two columns whatever stands beside it, in ems.
const PARTING_GAP: f64 = 2.75;

/// How far two sizes may differ and be one: a tenth.
const SIZE_GIVE: f64 = 0.1;

/// How much more room a line has to have had than the word took that begins the next,
/// in ems, for it to have ended before it had to.
const TO_SPARE: f64 = 0.1;

/// How much more room than the next word takes a line may have where whoever set the
/// paragraph had its lines end evenly, in ems: with more it ended by itself.
const EVENED: f64 = 3.0;

/// How far in from the line above it a line begins that is indented, in ems, at
/// the least.
const INDENT: f64 = 0.5;

/// How much wider than those beside it a step from one line to the next is that
/// parts two paragraphs: by a quarter.
const PARTED: f64 = 1.25;

/// The runs of a page no paragraph has, each by the drawing that shows it and its
/// place in that, with what it is of.
pub(super) type Free<'p> = BTreeMap<(usize, usize), Whose<'p>>;

/// Where each glyph of a run is read, by the drawing and its place in that: in which
/// block, and which of all of them it is.
type Places = BTreeMap<(usize, usize), Vec<Option<(usize, usize)>>>;

/// What one stream draws of one block, which one element holds or none does.
struct Group {
    holder: usize,
    drawing: usize,
    glyphs: Vec<Stood>,
}

/// The corners an em box is told by.
fn corners(quad: &Quad) -> [u64; 4] {
    [quad.ll.0, quad.ll.1, quad.ur.0, quad.ur.1].map(f64::to_bits)
}

/// Where the runs `free` has are read by the blocks `blocks` has the page's text in,
/// each the em boxes of its glyphs in the order they read.
fn read_in(blocks: &[Vec<Quad>], drawings: &[Placed<'_>], free: &Free<'_>) -> Places {
    // Where each em box is shown: more than once by a text drawn over itself.
    let mut shown: BTreeMap<[u64; 4], VecDeque<(usize, usize, usize)>> = BTreeMap::new();
    let mut places = Places::new();
    for &(at, index) in free.keys() {
        let object = drawings
            .get(at)
            .and_then(|drawing| drawing.objects.get(index));
        let Some(ObjectKind::Text(run)) = object.map(|object| &object.kind) else {
            continue;
        };
        for (glyph, own) in run.glyphs.iter().enumerate() {
            let same = shown.entry(corners(&own.quad)).or_default();
            same.push_back((at, index, glyph));
        }
        places.insert((at, index), vec![None; run.glyphs.len()]);
    }
    let read = blocks.iter().enumerate();
    let read = read.flat_map(|(block, quads)| quads.iter().map(move |quad| (block, quad)));
    for (rank, (block, quad)) in read.enumerate() {
        let place = shown.get_mut(&corners(quad)).and_then(VecDeque::pop_front);
        let Some((at, index, glyph)) = place else {
            continue;
        };
        let run = places.get_mut(&(at, index));
        if let Some(place) = run.and_then(|run| run.get_mut(glyph)) {
            *place = Some((block, rank));
        }
    }
    // A glyph that says nothing is in no block, and is with the one before it in its
    // run, or else after it.
    for run in places.values_mut() {
        let mut last = run.iter().copied().flatten().next();
        for place in run {
            last = place.or(last);
            *place = last;
        }
    }
    go_on(&mut places, drawings, free);
    places
}

/// How far from the glyph it goes on after one stands at the most, in ems.
const GOES_ON: f64 = 0.5;

/// Whether one of two em boxes begins where the other ends, along a line or down a
/// column.
fn touches(a: &Quad, b: &Quad) -> bool {
    let apart = |p: (f64, f64), q: (f64, f64)| length((p.0 - q.0, p.1 - q.1));
    let near = GOES_ON * apart(a.ul, a.ll).max(apart(b.ul, b.ll));
    let edges = [(a.lr, b.ll), (a.ll, b.lr), (a.ll, b.ul), (a.ul, b.ll)];
    edges.iter().any(|(end, begin)| apart(*end, *begin) <= near)
}

/// Has each run none of whose glyphs says anything be with the one drawn before it, or
/// else after it, where it is of the same and stands beside it.
fn go_on(places: &mut Places, drawings: &[Placed<'_>], free: &Free<'_>) {
    let boxes = |(at, index): (usize, usize)| {
        let object = drawings.get(at)?.objects.get(index)?;
        let ObjectKind::Text(run) = &object.kind else {
            return None;
        };
        Some((run.glyphs.first()?.quad, run.glyphs.last()?.quad))
    };
    let runs: Vec<(usize, usize)> = free.keys().copied().collect();
    let pairs = || runs.iter().zip(runs.get(1..).unwrap_or_default());
    let forwards = pairs().map(|(before, after)| (*before, *after, true));
    let backwards = pairs()
        .rev()
        .map(|(before, after)| (*after, *before, false));
    for (from, to, on) in forwards.chain(backwards) {
        let silent = |run: &Vec<Option<_>>| run.iter().all(Option::is_none);
        if from.0 != to.0
            || free.get(&from) != free.get(&to)
            || !places.get(&to).is_some_and(silent)
        {
            continue;
        }
        let Some(((first, last), (begin, end))) = boxes(from).zip(boxes(to)) else {
            continue;
        };
        let place = places.get(&from).and_then(|run| match on {
            true => run
                .last()
                .copied()
                .flatten()
                .filter(|_| touches(&last, &begin)),
            false => run
                .first()
                .copied()
                .flatten()
                .filter(|_| touches(&end, &first)),
        });
        if let (Some(place), Some(run)) = (place, places.get_mut(&to)) {
            run.fill(Some(place));
        }
    }
}

/// The runs `free` has by the blocks they are read in, as `places` has it.
fn grouped(places: &Places, drawings: &[Placed<'_>], free: &Free<'_>) -> Vec<Group> {
    let mut groups: BTreeMap<(usize, Whose<'_>, usize), Vec<(usize, Stood)>> = BTreeMap::new();
    for ((at, index), run) in places {
        let (at, index) = (*at, *index);
        let Some((drawing, whose)) = drawings.get(at).zip(free.get(&(at, index))) else {
            continue;
        };
        let Some(object) = drawing.read.objects.get(index) else {
            continue;
        };
        let to_the_page = &object.state.graphics.ctm;
        let glyphs = standing(object, index, &drawing.names, to_the_page).unwrap_or_default();
        for (stood, place) in glyphs.into_iter().zip(run) {
            let Some((block, rank)) = place else {
                break;
            };
            let group = groups.entry((*block, *whose, at)).or_default();
            group.push((*rank, stood));
        }
    }
    let groups = groups.into_iter();
    let groups = groups.map(|((_, (holder, _), drawing), mut glyphs)| {
        crate::sort::by_key(&mut glyphs, |(rank, _)| *rank);
        Group {
            holder,
            drawing,
            glyphs: glyphs.into_iter().map(|(_, stood)| stood).collect(),
        }
    });
    groups.collect()
}

/// The paragraphs of the text `free` has, by the blocks `blocks` has the page's in, in
/// the order they are read in: of each the holder of what claims it, the drawing that
/// shows it and its lines.
pub(super) fn paragraphs(
    blocks: &[Vec<Quad>],
    drawings: &[Placed<'_>],
    free: &Free<'_>,
    stating: &[Stating<'_>],
) -> Vec<(usize, usize, Vec<Stretch>)> {
    let places = read_in(blocks, drawings, free);
    // Which of all of them the first of a paragraph's glyphs is.
    let rank = |at: usize, lines: &[Stretch]| {
        let glyphs = lines.iter().flat_map(|line| &line.glyphs);
        let ranks = glyphs.filter_map(|glyph| {
            let place = places.get(&(at, glyph.run))?.get(glyph.glyph);
            place.copied().flatten().map(|(_, rank)| rank)
        });
        ranks.min()
    };
    let mut out = Vec::new();
    for group in grouped(&places, drawings, free) {
        let at = group.drawing;
        let (Some(drawing), Some(stating)) = (drawings.get(at), stating.get(at)) else {
            continue;
        };
        for rows in boxes(group.glyphs) {
            let rows = cut(&rows, drawing.read).into_iter();
            let rows = rows.map(|row| row_of(row, stating, &drawing.names));
            for mut column in columns(rows) {
                let rtl = turned(&mut column);
                let mut column = VecDeque::from(column);
                for lines in divided(column.make_contiguous(), rtl) {
                    let lines = column.drain(..lines).map(|part| part.line);
                    let lines: Vec<Stretch> = lines.collect();
                    out.push((rank(at, &lines), (group.holder, at, lines)));
                }
            }
        }
    }
    crate::sort::by_key(&mut out, |(rank, _)| *rank);
    out.into_iter().map(|(_, found)| found).collect()
}

/// What stands in one column of a line of a block.
struct Part {
    line: Stretch,
    drawn: Visual,
    /// What it reads as: by itself, until it is known which way its column goes.
    reading: Reading,
    edges: Edges,
    /// Whether it begins as an item of a list does, itself or by what stands before it.
    item: bool,
    labelled: bool,
}

/// The parts `row` of one line, as they stand.
fn row_of(row: Vec<Stretch>, stating: &Stating<'_>, names: &PageResources) -> Vec<Part> {
    let read = row.into_iter().map(|line| {
        let drawn = line.line(stating, names, &BTreeMap::new());
        let reading = line.by_itself(&drawn);
        let text = reading.text();
        let item = is_item(&text);
        let label = item && text.split_whitespace().nth(1).is_none();
        let part = Part {
            edges: Edges::of(&line, &reading),
            item,
            labelled: false,
            line,
            drawn,
            reading,
        };
        (part, label)
    });
    let (mut parts, labels): (Vec<Part>, Vec<bool>) = read.unzip();
    // What a label by itself stands before is the item it is of.
    for (at, part) in parts.iter_mut().enumerate() {
        let before = if part.reading.is_right_to_left() {
            Some(at + 1)
        } else {
            at.checked_sub(1)
        };
        part.labelled = before.is_some_and(|before| labels.get(before) == Some(&true));
        part.item |= part.labelled;
    }
    parts
}

/// Has each line of `column` read the way they go together, and says whether that is from
/// right to left.
fn turned(column: &mut [Part]) -> bool {
    let lines = column.iter();
    let lines = lines.map(|part| (&part.drawn, &part.reading, part.edges));
    let goes = goes(&lines.collect::<Vec<_>>());
    for part in column {
        if part.reading.direction == goes {
            continue;
        }
        let order = part.drawn.order(goes);
        part.reading = part.line.read(&part.drawn, &order, goes);
        part.edges = Edges::of(&part.line, &part.reading);
        part.item = part.labelled || is_item(&part.reading.text());
    }
    goes == BaseDirection::RightToLeft
}

impl Part {
    /// An em of most of it, whatever one letter of it may be.
    fn em(&self) -> f64 {
        let sizes = self.line.letters().map(|(_, glyph)| glyph.on.tall);
        middle(sizes.collect()).unwrap_or(self.edges.baseline.tall)
    }
}

/// A column of a box, as far down as it has been gone through.
struct Column {
    lines: Vec<Part>,
    /// From where to where along its lines they go.
    room: (f64, f64),
    /// An em of the last of them.
    em: f64,
}

/// `rows`, the lines of a box from the top down in their parts, in the columns those
/// stand in: each part in that of the lines over it, where it stands under that column
/// alone, nothing else of its row does and the two are of one size.
fn columns(rows: impl Iterator<Item = Vec<Part>>) -> Vec<Vec<Part>> {
    let mut done: Vec<Vec<Part>> = Vec::new();
    // By where they begin along the lines: no two go over one place.
    let mut open: BTreeMap<Along, Column> = BTreeMap::new();
    for row in rows {
        // The columns each part stands under, and how many parts each column has under
        // it.
        let mut over: Vec<Vec<Along>> = Vec::with_capacity(row.len());
        let mut under: BTreeMap<Along, usize> = BTreeMap::new();
        for part in &row {
            let (from, to) = (part.edges.from, part.edges.to);
            let before = open.range(..Along(to)).rev();
            let reach = before.take_while(|(_, column)| column.room.1 > from);
            let columns: Vec<Along> = reach.map(|(at, _)| *at).collect();
            for column in &columns {
                *under.entry(*column).or_insert(0) += 1;
            }
            over.push(columns);
        }
        let mut ended: BTreeMap<Along, Column> = BTreeMap::new();
        for column in under.keys() {
            ended.extend(open.remove(column).map(|ended| (*column, ended)));
        }
        for (part, over) in row.into_iter().zip(over) {
            let (room, em) = ((part.edges.from, part.edges.to), part.em());
            let one = match &over[..] {
                [one] if under.get(one) == Some(&1) => ended.remove(one),
                _ => None,
            };
            let mut column = Column {
                lines: Vec::new(),
                room,
                em,
            };
            if let Some(one) = one {
                match (one.em - em).abs() <= SIZE_GIVE * one.em.max(em) {
                    true => (column.lines, column.room) = (one.lines, both(one.room, room)),
                    false => done.push(one.lines),
                }
            }
            column.lines.push(part);
            let other = open.insert(Along(column.room.0), column);
            done.extend(other.map(|column| column.lines));
        }
        done.extend(ended.into_values().map(|column| column.lines));
    }
    done.extend(open.into_values().map(|column| column.lines));
    done
}

/// How wide the first `words` words of `line` are together, which reads as `reading`: what
/// stands before the last of as many places anything ends a line at, a space or one beside
/// an ideograph (UAX #14). Not everything ends one after a hyphen.
pub(super) fn first_words(line: &Stretch, reading: &Reading, words: usize) -> f64 {
    let text = reading.text();
    let ends = |at: &usize| {
        let (before, after) = (text.get(..*at), text.get(*at..));
        let before = before.and_then(|before| before.chars().next_back());
        let after = after.and_then(|after| after.chars().next());
        before.is_some_and(char::is_whitespace) || before.into_iter().chain(after).any(ideographic)
    };
    let breaks = opportunities(&text, Tailoring::UAX14).into_iter();
    let mut breaks = breaks.map(|end| end.at).filter(ends);
    let end = words.checked_sub(1).and_then(|last| breaks.nth(last));
    let end = end.unwrap_or(text.len());
    let mut at = 0;
    let word = reading.units.iter().take_while(|unit| {
        let inside = at < end;
        at += unit.text.len();
        inside
    });
    let rooms = word
        .filter(|unit| !unit.is_blank())
        .map(|unit| line.room(unit));
    rooms.reduce(both).map_or(0.0, |(from, to)| to - from)
}

/// Whether a line at `above` had room for what begins the next one, `wide` and an em of it
/// `em`, after a space as wide as its own: `room` is what it left of the lines' box.
pub(super) fn had_room(above: &Edges, room: f64, wide: f64, em: f64) -> bool {
    room > space_after(above, em) + wide + TO_SPARE * em
}

/// How wide the space would be between a line at `above` and what begins the next one, an em
/// of which is `em`.
pub(super) fn space_after(above: &Edges, em: f64) -> f64 {
    above.space.unwrap_or(WORD_SPACE * em)
}

/// Whether a line at `above`, which left `room` of the lines' box, ended though it need not
/// have: it had room for the first two words of `below`, the line after it, which reads as
/// `reading`, or for the first of them and more than lines that are to end evenly leave.
pub(super) fn ended_early(above: &Edges, room: f64, below: &Stretch, reading: &Reading) -> bool {
    let [one, two] = [1, 2].map(|words| first_words(below, reading, words));
    let em = below.baseline.tall;
    had_room(above, room, two.min(one + EVENED * em), em)
}

/// A part of a line with no space in it as wide as one between two columns.
struct Inked {
    from: f64,
    to: f64,
    /// The first of its glyphs.
    first: usize,
    /// How much wider than one between two words the space before it is.
    apart: f64,
}

/// `line` in such parts.
fn inked(line: &Stretch, read: &StreamObjects) -> Vec<Inked> {
    let em = line.baseline.tall;
    let mut out: Vec<Inked> = Vec::new();
    // How wide the spaces are that stand here: one, or the two a sentence may end in.
    let mut spaces: Vec<f64> = Vec::new();
    for (place, glyph) in line.letters() {
        let text = match read.objects.get(glyph.run).map(|object| &object.kind) {
            Some(Drawn::Text(run)) => run.glyphs.get(glyph.glyph).map(|glyph| &*glyph.text),
            _ => None,
        };
        let blank = |text: &str| !text.is_empty() && text.chars().all(char::is_whitespace);
        if text.is_some_and(blank) {
            spaces.push(glyph.to - glyph.from);
            continue;
        }
        let between = match spaces.iter().take(2).sum() {
            0.0 => WORD_SPACE * em,
            between => between,
        };
        spaces.clear();
        let apart = |last: &Inked| glyph.from - last.to - between;
        match out.last_mut() {
            Some(last) if apart(last) < COLUMN_GAP * em => last.to = last.to.max(glyph.to),
            last => {
                let apart = last.map_or(0.0, |last| apart(last));
                out.push(Inked {
                    from: glyph.from,
                    to: glyph.to,
                    first: place,
                    apart,
                });
            }
        }
    }
    out
}

/// What a line beside another says of a space in that one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    /// That a column goes down there: a part of it begins where the space ends, or
    /// one that another follows ends where it begins.
    Edge,
    /// That none does: it goes on over the middle of it.
    Over,
    /// Nothing.
    Neither,
}

/// What `ink`, that of a line beside another, says of the space from `from` to `to`
/// in it, an em `em`.
fn beside(ink: &[Inked], (from, to): (f64, f64), em: f64) -> Beside {
    let near = |a: f64, b: f64| (a - b).abs() <= FLUSH_EMS * em;
    // The parts it has in reach of the space.
    let first = ink.partition_point(|part| part.to < from - em);
    let parts = ink.iter().enumerate().skip(first);
    let mut parts = parts.take_while(|(_, part)| part.from <= to + em);
    let mut over = false;
    let edge = parts.any(|(at, part)| {
        over |= part.from < (from + to) / 2.0 && (from + to) / 2.0 < part.to;
        near(part.from, to) || (near(part.to, from) && at + 1 < ink.len())
    });
    match (edge, over) {
        (true, _) => Beside::Edge,
        (false, true) => Beside::Over,
        (false, false) => Beside::Neither,
    }
}

/// The lines `rows` of a box, one under another, each in the parts a column goes down
/// between: cut at a space no word space is stretched to; at one two columns may have
/// between them, where a line above or below has an edge and none goes on over it; and
/// where they say nothing at a wide one, unless the line fills the box as they do,
/// which is what stretches its spaces.
fn cut(rows: &[Stretch], read: &StreamObjects) -> Vec<Vec<Stretch>> {
    let ink: Vec<Vec<Inked>> = rows.iter().map(|row| inked(row, read)).collect();
    let ends = |ink: &[Inked]| Some((ink.first()?.from, ink.last()?.to));
    let mut out = Vec::with_capacity(rows.len());
    for (at, (row, own)) in rows.iter().zip(&ink).enumerate() {
        let em = row.baseline.tall;
        let others = [at.checked_sub(1), at.checked_add(1)];
        let others: Vec<&Vec<_>> = others.into_iter().filter_map(|at| ink.get(at?)).collect();
        let filled = others.iter().any(|other| {
            let near = |a: f64, b: f64| (a - b).abs() <= FLUSH_EMS * em;
            let both = ends(own).zip(ends(other));
            both.is_some_and(|(own, other)| near(own.0, other.0) && near(own.1, other.1))
        });
        let mut parts = Vec::new();
        let mut from = 0;
        for pair in own.windows(2) {
            let [last, next] = pair else {
                continue;
            };
            let space = (last.to, next.from);
            let says = others.iter().map(|other| beside(other, space, em));
            let says: Vec<Beside> = says.collect();
            let cut = match (says.contains(&Beside::Edge), says.contains(&Beside::Over)) {
                _ if next.apart > PARTING_GAP * em => true,
                (edge, false) => edge || (next.apart > WIDE_GAP * em && !filled),
                _ => false,
            };
            if cut {
                parts.extend(row.part(from..next.first));
                from = next.first;
            }
        }
        parts.extend(row.part(from..row.glyphs.len()));
        out.push(parts);
    }
    out
}

/// Whether `text` begins as an item of a list does, with a mark or a number, or has no
/// letter at all, as a mark or a number by itself.
fn is_item(text: &str) -> bool {
    let label = text.split_whitespace().next().unwrap_or_default();
    let mut letters = label.chars();
    if let (Some(mark), None) = (letters.next(), letters.next()) {
        if !mark.is_alphanumeric() {
            return true;
        }
    }
    let number = label.strip_suffix(['.', ')', '\u{3001}', '\u{FF0E}', '\u{FF09}']);
    let number = number.map(|number| number.trim_start_matches(['(', '\u{FF08}']));
    let numbers = number.is_some_and(|number| {
        let one = number.chars().count() == 1;
        let of = |any: &dyn Fn(char) -> bool| !number.is_empty() && number.chars().all(any);
        one || of(&|c| c.is_numeric() || c == '.')
            || of(&|c| matches!(c, 'i' | 'v' | 'x'))
            || of(&|c| matches!(c, 'I' | 'V' | 'X'))
    });
    numbers || !text.chars().any(char::is_alphabetic)
}

/// Whether the lines at `edges`, read from and to `read`, begin at one place or at two,
/// as those of several paragraphs do whose first lines are indented: more than half of
/// them, which those that stand by their ends hardly do.
fn at_two_places(edges: &[&Edges], read: &[(f64, f64)]) -> bool {
    let em = edges.first().map_or(0.0, |edges| edges.baseline.tall);
    let mut from: Vec<f64> = read.iter().map(|(from, _)| *from).collect();
    crate::sort::by(&mut from, f64::total_cmp);
    let places = from.chunk_by(|a, b| b - a <= KERNED_EMS * em);
    let mut lines: Vec<usize> = places
        .map(<[f64]>::len)
        .filter(|lines| *lines > 1)
        .collect();
    crate::sort::by_key(&mut lines, |lines| Reverse(*lines));
    from.len() >= 4 && 2 * lines.iter().take(2).sum::<usize>() > from.len()
}

/// How many lines each paragraph of a column has, whose lines are `lines`, one under
/// another and read from right to left or not. Another begins after a step wider than
/// those beside it, after a line that had room for the word that begins the next, with the
/// next item of a list, and where a line is indented as the first of a paragraph is.
fn divided(lines: &[Part], rtl: bool) -> Vec<usize> {
    let edges: Vec<&Edges> = lines.iter().map(|line| &line.edges).collect();
    let set = alignment(&edges, &|_| false, rtl, by_itself(&edges, None));
    let read: Vec<(f64, f64)> = edges.iter().map(|edges| edges.read(rtl)).collect();
    // Whether they stand where they begin, not where they end or in the middle. Lines
    // that all fill the box, those that begin paragraphs indented, end at one place too.
    let begins = match set {
        Alignment::Justify => true,
        Alignment::Center => false,
        side => (side == Alignment::Right) == rtl || at_two_places(&edges, &read),
    };
    let (least, greatest) = read.iter().copied().reduce(both).unwrap_or_default();
    let steps = edges.windows(2).filter_map(|pair| match pair {
        [above, below] => Some(above.baseline.across - below.baseline.across),
        _ => None,
    });
    let steps: Vec<f64> = steps.collect();
    let usual = middle(steps.clone());

    // Whether the step down to `line` is a wide one.
    let wide = |line: usize| {
        let own = line.checked_sub(1);
        let beside = [own.and_then(|own| own.checked_sub(1)), Some(line)];
        let beside = beside
            .into_iter()
            .filter_map(|step| steps.get(step?).copied());
        let least = beside.chain(usual).fold(f64::INFINITY, f64::min);
        own.and_then(|own| steps.get(own))
            .is_some_and(|own| *own > PARTED * least)
    };
    // Whether the line over `line` had room for the word that begins it.
    let over_had_room = |line: usize| {
        let above = line.checked_sub(1).and_then(|above| lines.get(above));
        let (Some(above), Some(own)) = (above, lines.get(line)) else {
            return false;
        };
        let (from, to) = above.edges.read(rtl);
        let room = match set {
            _ if begins => greatest - to,
            Alignment::Center => (greatest - to) + (from - least),
            _ => from - least,
        };
        let word = first_words(&own.line, &own.reading, 1);
        had_room(&above.edges, room, word, own.edges.baseline.tall)
    };
    // Whether `line` begins a paragraph, wherever it begins, after one that begins with
    // the line `first`.
    let begun = |line: usize, first: usize| {
        let items = [first, line].map(|line| lines.get(line).is_some_and(|line| line.item));
        wide(line) || over_had_room(line) || items == [true, true]
    };
    // How far further in than the line over it each begins, in ems.
    let further = |line: usize| {
        let (above, own) = (read.get(line.checked_sub(1)?)?, read.get(line)?);
        Some((own.0 - above.0) / lines.get(line)?.edges.baseline.tall)
    };

    let mut out = Vec::new();
    let mut first = 0;
    for line in 1..lines.len() {
        let in_by = further(line).filter(|_| begins).unwrap_or(0.0);
        let indented = if line - 1 == first {
            // The first line of a paragraph may stand in or out from the others: it is
            // this one that is a first line where the next goes on further out.
            let goes_on = further(line + 1).is_some_and(|by| by < -INDENT);
            in_by > INDENT && goes_on && !begun(line + 1, first)
        } else {
            in_by.abs() > INDENT
        };
        if indented || begun(line, first) {
            out.push(line - first);
            first = line;
        }
    }
    out.push(lines.len() - first);
    out
}

#[cfg(test)]
mod tests {
    use super::is_item;

    /// What marks and numbers the items of lists have, and what other lines begin with.
    #[test]
    fn an_item_is_told_by_its_label() {
        for text in [
            "\u{2022} a mark",
            "- a dash",
            "\u{F0B7} a sign of a font of signs",
            "1. one",
            "12) twelve",
            "(3) three",
            "2.1. a number of numbers",
            "a) a letter",
            "(iv) four",
            "XII. twelve",
            "\u{FF08}1\u{FF09}\u{3000}one",
            // No text at all.
            "7",
            "1995 \u{2013} 2003",
            "\u{2022}",
        ] {
            assert!(is_item(text), "{text:?}");
        }
        for text in [
            "A word",
            "a word",
            "e.g. this",
            "Mr. Smith",
            "one) two",
            "-dashed",
            "3 apples",
            "\u{4F7F}\u{7528}",
        ] {
            assert!(!is_item(text), "{text:?}");
        }
    }
}
