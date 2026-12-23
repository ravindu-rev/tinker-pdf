//! What the lines of a paragraph read as: which way it goes, and each of them as a line of
//! one that goes that way, with those round it (`docs/design/text-editing.md`, "What it
//! reads as").

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::text::FLUSH_EMS;
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use super::edges::{both, Edges, Frame};
use super::stretch::{Reading, Stating, Stretch, Visual};
use crate::resources::PageResources;
use crate::text_order::paragraph::{add_line, said, Round};

/// Of how many lines a paragraph is said to be whose lines are known to be those of one:
/// as many as a page has to show for a line to be read with those round it wherever they
/// say more of it than it does ([`Round::order`]).
const KNOWN: usize = 3;

/// Which way a paragraph goes that has `lines`, each with what it reads as by itself and
/// where that stands: as those of them do that say, one that begins and ends in words that
/// read the other way being taken for a line of those; where some go one way and some the
/// other, from the side they are flush with; where that is neither or both, as most of them
/// do; and else the way more of its letters go.
pub(super) fn goes(lines: &[(&Visual, &Reading, Edges)]) -> BaseDirection {
    use BaseDirection::{LeftToRight, RightToLeft};
    if !lines.iter().any(|(drawn, ..)| drawn.turns()) {
        return LeftToRight;
    }
    let leans = lines.iter().map(|(drawn, reading, _)| drawn.leans(reading));
    let leans: Vec<BaseDirection> = leans.flatten().collect();
    let left = leans.iter().filter(|way| **way == LeftToRight).count();

    let flush = |side: fn(&Edges) -> f64| {
        let shown = lines.iter().map(|(_, _, edges)| edges);
        let shown: Vec<&Edges> = shown.filter(|edges| edges.to > edges.from).collect();
        let room = shown.iter().map(|edges| (side(edges), side(edges)));
        let em = shown.iter().map(|edges| edges.baseline.tall);
        let (least, greatest) = room.reduce(both).unwrap_or_default();
        greatest - least <= FLUSH_EMS * em.fold(0.0, f64::max)
    };
    let letters = |ways: &[BidiClass]| {
        let texts = lines.iter().map(|(_, reading, _)| reading.text());
        let count = |text: String| {
            let own = text.chars().filter(|c| ways.contains(&bidi_class(*c)));
            own.count()
        };
        texts.map(count).sum::<usize>()
    };
    let right = leans.len() - left;
    let side = match (left, right) {
        (0, _) | (_, 0) => Ordering::Equal,
        _ => flush(|edges| edges.from).cmp(&flush(|edges| edges.to)),
    };
    let way = side.then(left.cmp(&right)).then_with(|| {
        let right = letters(&[BidiClass::R, BidiClass::AL]);
        letters(&[BidiClass::L]).cmp(&right)
    });
    match way {
        Ordering::Less => RightToLeft,
        _ => LeftToRight,
    }
}

/// How `lines`, those of one paragraph, are set, and what each of them reads as; `None` of
/// none. `names` has the names of the stream that draws them, and `declared` is which way
/// the document says the paragraph goes. The text a sequence states for glyphs on several of
/// them, which say something else themselves, is read on the first.
pub(super) fn readings(
    lines: &[Stretch],
    stating: &Stating<'_>,
    names: &PageResources,
    declared: Option<BaseDirection>,
) -> Option<(Frame, Vec<Reading>)> {
    let drawn = |given: &BTreeMap<usize, BTreeMap<usize, &str>>| {
        let none = BTreeMap::new();
        let lines = lines.iter().enumerate();
        let given = |at| given.get(&at).unwrap_or(&none);
        let drawn = lines.map(|(at, line)| line.line(stating, names, given(at)));
        drawn.collect::<Vec<Visual>>()
    };
    let (frame, readings) = read(lines, &drawn(&BTreeMap::new()), declared)?;
    let given = across(&readings, stating);
    match given.is_empty() {
        true => Some((frame, readings)),
        false => read(lines, &drawn(&given), declared),
    }
}

/// What each of `lines`, which show `drawn`, reads as in the paragraph they are.
fn read(
    lines: &[Stretch],
    drawn: &[Visual],
    declared: Option<BaseDirection>,
) -> Option<(Frame, Vec<Reading>)> {
    let shown = || lines.iter().zip(drawn);
    let turns = drawn.iter().any(Visual::turns);
    let goes = match declared.filter(|_| turns) {
        Some(declared) => declared,
        None => {
            let alone = shown().map(|(line, drawn)| line.by_itself(drawn));
            let alone: Vec<Reading> = alone.collect();
            let lines = shown().zip(&alone).map(|((line, drawn), reading)| {
                let edges = Edges::of(line, reading);
                (drawn, reading, edges)
            });
            goes(&lines.collect::<Vec<_>>())
        }
    };
    let rtl = goes == BaseDirection::RightToLeft;
    let mut orders: Vec<Vec<usize>> = drawn.iter().map(|drawn| drawn.order(goes)).collect();
    let readings = |orders: &[Vec<usize>]| {
        let read = shown().zip(orders);
        let read = read.map(|((line, drawn), order)| line.read(drawn, order, goes));
        read.collect::<Vec<Reading>>()
    };
    let alone = readings(&orders);
    let frame = Frame::of(lines, &alone, rtl)?;
    if !turns
        || !round(
            drawn,
            &alone,
            &frame.ended(lines, &alone),
            goes,
            &mut orders,
        )
    {
        return Some((frame, alone));
    }
    let read = readings(&orders);
    Some((Frame::of(lines, &read, rtl)?, read))
}

/// Puts in order again those of the lines `drawn`, which read as `alone` each by itself, that
/// their paragraph, which goes `goes`, would have drawn otherwise, as extraction does: each
/// with those before it as they were read and those after it, up to one that ended though it
/// had room for more, which is the last of a paragraph to whoever set it. Whether there is
/// any.
fn round(
    drawn: &[Visual],
    alone: &[Reading],
    ended: &[bool],
    goes: BaseDirection,
    orders: &mut [Vec<usize>],
) -> bool {
    let texts: Vec<String> = alone.iter().map(Reading::text).collect();
    let says: Vec<String> = texts.iter().map(|text| said(text)).collect();
    let mut is_any = false;
    let mut first = 0;
    while first < drawn.len() {
        let end = (first..drawn.len()).find(|line| ended.get(*line) == Some(&true));
        let end = end.map_or(drawn.len(), |last| last + 1);
        let mut before = String::new();
        for line in first..end {
            let (Some(own), Some(text)) = (drawn.get(line), texts.get(line)) else {
                continue;
            };
            let Some(order) = orders.get_mut(line) else {
                continue;
            };
            let after = says.get(line + 1..end).unwrap_or_default();
            let of = own.before_the_end(goes);
            let texts = own.texts();
            let visual = texts.get(of.clone()).unwrap_or_default();
            let alone = order.iter().filter(|at| of.contains(at));
            let alone: Vec<usize> = alone.map(|at| at - of.start).collect();
            let round = Round::of(&before, text.trim_end(), after.iter().map(String::as_str));
            let again = round.order(visual, &alone, goes, KNOWN);
            let likelier = round.likelier(visual, again.as_ref().unwrap_or(&alone), goes);
            let again = likelier.or(again).filter(|_| end - first > 1);
            let Some(again) = again else {
                add_line(&mut before, text);
                continue;
            };
            is_any = true;
            *order = own.with_the_end(&of, &again, goes);
            add_line(&mut before, &own.says(order));
        }
        first = end;
    }
    is_any
}

/// What each line of `readings` has to read, by the sequence that states it, of the texts
/// stated for glyphs on several of them, which say something else themselves.
fn across<'s>(
    readings: &[Reading],
    stating: &Stating<'s>,
) -> BTreeMap<usize, BTreeMap<usize, &'s str>> {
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
    given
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
