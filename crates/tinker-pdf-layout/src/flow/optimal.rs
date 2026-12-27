//! Breaking a paragraph into the lines that are the best together
//! ([`crate::LineBreaking::Optimal`]).
//!
//! A line filled with all that it has room for leaves the next one what is left, so a loose
//! line comes of a full one before it. Here the lines of a paragraph are chosen at once: of
//! all the ways to break it at the places where it may be broken (UAX #14's opportunities and
//! the points of its words, as [`Builder::fit`] has them), one whose **demerits** are the
//! least in all. The method is that of D. E. Knuth and M. F. Plass, *Breaking Paragraphs into
//! Lines* (Software: Practice and Experience 11, 1981), and `docs/design/epub-layout.md` has
//! the measure that is used here with its reasons:
//!
//! - a line is `slack` short of the measure, and has something to take that up with: half of
//!   each of its spaces where it is justified, and [`LEAST`] of an em at the least, and an em at
//!   each side that is ragged where it is not. Its **badness** is a hundred times the cube of
//!   the one over the other, and goes on from [`LOOSE`] as that does and not by the cube; that
//!   of a paragraph's last line is nothing;
//! - its demerits are the square of one more than its badness and its **penalty**, which is
//!   [`HYPHEN`] for a line that ends in a hyphen that the break puts there; and two of those one
//!   after the other have [`HYPHENS`] more.
//!
//! No line is wider than its measure, but one that has a single piece on it that nothing
//! breaks, which is what it is without this.
//!
//! # What it costs
//!
//! The places are walked once, and from each the lines that can begin there are looked at to
//! the first that is too long: the walk is linear in the text, for a measure of any width has
//! room for so many. Two bounds hold it to that: [`MOST_ON_A_LINE`], and [`MOST_PLACES`] beside
//! floats, where what a line has room for goes by how far down it is. A paragraph that goes
//! over either is broken line by line.

use std::collections::BTreeMap;

use tinker_pdf_css::property::{TextAlign, TextJustify};

use super::protruding::{both, Closing, Edges, Room, Text};
use super::{ends_in_hyphen, spaces_in, Builder, Consumed, EPSILON};
use crate::metrics::Metrics;
use crate::uax14::Opportunity;
use crate::Refusal;

/// What a justified line has at the least to take its slack up with, in ems: less than half of
/// any font's space, so that a line of one word is worse than the same with another on it.
const LEAST: f64 = 0.0625;
/// How many times its stretch a line's slack is from which on its badness goes up as that does,
/// and no longer by the cube: one line that nothing can be done about would drown what all the
/// others of its paragraph come to.
const LOOSE: f64 = 5.0;
/// The penalty of a line that ends in a hyphen which is not in the text.
const HYPHEN: f64 = 50.0;
/// The demerits of the second of two such lines, beside its own.
const HYPHENS: f64 = 3_000.0;
/// How many of the places where the text may be broken a line is looked at to.
const MOST_ON_A_LINE: usize = 256;
/// How many places down the page one line of a paragraph may begin at.
const MOST_PLACES: usize = 32;
/// How many times a paragraph's lines are chosen, which is again where one was not as wide as
/// it was taken to be: a line beside floats is so where one over it is higher than the strut.
const MOST_AGAIN: usize = 8;
/// How many lines are looked at for one of the budget's breaks.
const LOOKS: usize = 16;

/// How bad a line is that is `slack` short of its measure and has `stretch` to take that up
/// with.
fn badness(slack: f64, stretch: f64) -> f64 {
    if slack <= EPSILON {
        return 0.0;
    }
    // Only a font of no size has none, whose lines are all alike.
    let ratio = if stretch > 0.0 {
        slack / stretch
    } else {
        LOOSE
    };
    let cubed = ratio.min(LOOSE);
    100.0 * cubed * cubed * cubed * (ratio / cubed)
}

/// The demerits of a line that is so bad, `penalty` being that of its end.
fn demerits(badness: f64, penalty: f64) -> f64 {
    let line = 1.0 + badness + penalty;
    line * line
}

/// A place where the text may be broken, or where it begins or ends.
#[derive(Clone, Copy, Debug)]
struct Stop {
    /// How many bytes of the text are before it.
    at: usize,
    /// How far the text from the first stop to this one is, set in one line.
    along: f64,
    /// How much of that is spaces that a justified line stretches.
    spaces: f64,
    /// What the text from here to the next stop takes at the beginning of a line, and how much
    /// less than in the middle of one.
    first: f64,
    gained: f64,
    /// The spaces before it, which hang at the end of a line.
    trailing: f64,
    /// The hyphen that a line has that ends here, if it has one.
    hyphen: Option<f64>,
    /// How much of the first character after it is past the edge of a line that begins here,
    /// and of the last before it past that of one that ends here.
    opening: f64,
    closing: Closing,
    /// How many of the characters before it go against the paragraph.
    against: usize,
}

impl Stop {
    /// What is past the edges of the line from here to another.
    fn past(&self, to: &Stop, room: Room) -> f64 {
        if to.against > self.against {
            return 0.0;
        }
        let (opening, closing) = both(self.opening, to.closing, self.at, room);
        opening + closing
    }
}

/// The places of the rest of a paragraph, from where one of its lines begins.
#[derive(Clone, Debug, Default)]
pub(super) struct Stops {
    stops: Vec<Stop>,
    /// Whether the last of them is the paragraph's end, and whether a break is forced there.
    ends: bool,
    hard: bool,
}

/// A line that was chosen: the stops that it is between, and the measure that it is for.
#[derive(Clone, Copy, Debug)]
struct Chosen {
    from: usize,
    to: usize,
    room: Room,
}

/// The lines that a paragraph is broken into.
#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    stops: Stops,
    /// The next one last.
    lines: Vec<Chosen>,
    /// How many times they were chosen.
    again: usize,
    /// Up to where the text is broken line by line, once a bound is passed.
    left_until: usize,
}

#[cfg(test)]
thread_local! {
    /// How many lines were looked at on this thread, which a test holds to what the text has.
    pub(crate) static LOOKED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The text of an inline formatting context and what its lines are in, as
/// [`Builder::lines`] has them.
#[derive(Clone, Copy)]
pub(super) struct Context<'c> {
    pub text: Text<'c>,
    pub container: &'c Consumed,
    /// The points of `hyphens: auto`, in order.
    pub automatic: &'c [usize],
    /// What may be past the edges of its lines, and whether those read from the right.
    pub edges: &'c Edges,
    pub rtl: bool,
    /// The left edge of the box that the lines are in, and how wide it is.
    pub left: f64,
    pub width: f64,
}

/// A way to come to a place at a height down the page: the least of its demerits.
#[derive(Clone, Copy, Debug)]
struct Way {
    stop: usize,
    /// Where the next line would begin, and infinity where no float is as far down.
    y: f64,
    demerits: f64,
    /// The one of those before it that its last line begins at, and the line's measure.
    before: usize,
    room: Room,
}

impl<M: Metrics> Builder<'_, M> {
    /// Where the line ends that begins at `start` and has so much `room`, and whether a break
    /// is forced there; or nothing where that is [`Builder::fit`]'s to say. `opportunities`
    /// are those after the line's beginning, and `plan` is kept from line to line.
    pub(super) fn planned(
        &mut self,
        plan: &mut Plan,
        text: &Context<'_>,
        opportunities: &[Opportunity],
        start: usize,
        room: Room,
    ) -> Result<Option<(usize, bool)>, Refusal> {
        if start < plan.left_until {
            return Ok(None);
        }
        let begins = |line: &Chosen| {
            let stop = plan.stops.stops.get(line.from);
            stop.is_some_and(|stop| stop.at == start)
        };
        let next = plan.lines.last().copied().filter(begins);
        let is_as_planned = |line: &Chosen| {
            let is_as_wide = (line.room.width - room.width).abs() <= EPSILON;
            is_as_wide && (line.room.start, line.room.end) == (room.start, room.end)
        };
        if !next.as_ref().is_some_and(is_as_planned) {
            let from = match next {
                Some(line) => line.from,
                None => {
                    plan.stops = self.stops(text, opportunities, start);
                    plan.again = 0;
                    0
                }
            };
            plan.again += 1;
            let lines = match plan.again <= MOST_AGAIN {
                true => self.choose(&plan.stops, from, room, text)?,
                false => None,
            };
            plan.lines = lines.unwrap_or_default();
            if plan.lines.is_empty() {
                // What is over the bounds is so from each of its lines on.
                plan.left_until = plan.stops.stops.last().map_or(0, |stop| stop.at);
                return Ok(None);
            }
        }
        let to = plan.lines.pop().map(|line| line.to);
        let end = to.and_then(|to| {
            let stop = plan.stops.stops.get(to)?;
            let is_last = to + 1 == plan.stops.stops.len();
            Some((stop.at, is_last && plan.stops.hard))
        });
        Ok(end)
    }

    /// The places where the paragraph may be broken from `start` on: to the first where it has
    /// to be, or to a piece that no line has room for, which is a line by itself.
    fn stops(&self, text: &Context<'_>, opportunities: &[Opportunity], start: usize) -> Stops {
        let Text {
            content,
            spans,
            pieces,
        } = text.text;
        let place = (text.left, text.width);
        let whole = text.edges.room(place, place, (0.0, text.rtl));
        let mut last = Stop {
            at: start,
            along: 0.0,
            spaces: 0.0,
            first: 0.0,
            gained: 0.0,
            trailing: 0.0,
            hyphen: None,
            opening: self.opening(text.edges, text.text, start),
            closing: Closing::default(),
            against: text.edges.against(start),
        };
        let mut out = Stops::default();
        for opportunity in opportunities {
            let at = opportunity.at;
            let hard = opportunity.mandatory && at < content.len();
            if !self.wrappable(spans, pieces, at) && !hard {
                continue;
            }
            let along = self.measure(content, spans, pieces, last.at, at, start);
            let first = self.measure(content, spans, pieces, last.at, at, last.at);
            let trailing = self.trailing(content, spans, pieces, last.at, at);
            let is_hyphenated = !hard
                && at < content.len()
                && ends_in_hyphen(content, spans, pieces, text.automatic, at);
            let hyphen = self.hyphen_width(content, spans, pieces, text.automatic, at);
            let hyphen = is_hyphenated.then_some(hyphen);
            let next = Stop {
                at,
                along: last.along + along,
                spaces: last.spaces + self.stretched(text, last.at, at),
                first: 0.0,
                gained: 0.0,
                trailing,
                hyphen,
                opening: self.opening(text.edges, text.text, at),
                closing: self.closing(text.edges, text.text, (last.at, at), is_hyphenated),
                against: text.edges.against(at),
            };
            let natural = first - trailing + hyphen.unwrap_or(0.0);
            if natural - last.past(&next, whole) > text.width + EPSILON {
                break;
            }
            last.first = first - trailing;
            last.gained = along - first;
            out.stops.push(last);
            last = next;
            if hard || at >= content.len() {
                (out.ends, out.hard) = (true, hard);
                break;
            }
        }
        out.stops.push(last);
        out
    }

    /// How wide the spaces are that a justified line stretches in some of the text.
    fn stretched(&self, text: &Context<'_>, from: usize, to: usize) -> f64 {
        let Text {
            content,
            spans,
            pieces,
        } = text.text;
        let first = spans.partition_point(|&(_, end, _)| end <= from);
        let spans = spans.get(first..).unwrap_or_default().iter();
        let widths = spans.take_while(|(start, ..)| *start < to).map(|span| {
            let (start, end, piece) = *span;
            let slice = content.get(start.max(from)..end.min(to));
            let count = spaces_in(slice.unwrap_or_default());
            match pieces.get(piece).map(|piece| &piece.style) {
                Some(style) if count > 0 && style.text_justify != TextJustify::None => {
                    let spacing = style.letter_spacing + style.word_spacing;
                    count as f64 * (self.advance_of(" ", &style.font()) + spacing).max(0.0)
                }
                _ => 0.0,
            }
        });
        widths.sum()
    }

    /// The lines from the stop `from` on whose demerits are the least in all, the last one
    /// first, where the first of them has so much `available`; or none where one of the bounds
    /// is passed, or the first line has no room for anything.
    fn choose(
        &mut self,
        stops: &Stops,
        from: usize,
        available: Room,
        text: &Context<'_>,
    ) -> Result<Option<Vec<Chosen>>, Refusal> {
        let container = text.container;
        let height = container.line_height.max(0.0);
        let is_justified = container.text_align == TextAlign::Justify;
        let least = LEAST * container.font_size;
        let ragged = match container.text_align {
            TextAlign::Center => 2.0 * container.font_size,
            _ => container.font_size,
        };
        let last = stops.stops.len().saturating_sub(1);
        // The ways to each stop, which are as many as there are heights to begin at there.
        let mut ways: Vec<Way> = vec![Way {
            stop: from,
            y: self.cursor(),
            demerits: 0.0,
            before: 0,
            room: Room::of(0.0),
        }];
        let mut at: Vec<Vec<usize>> = vec![Vec::new(); last + 1];
        if let Some(first) = at.get_mut(from) {
            first.push(0);
        }
        let mut bands = BTreeMap::new();
        let mut steps = 0;
        for begin in from..last {
            let here = at.get(begin).cloned().unwrap_or_default();
            let Some(stop) = stops.stops.get(begin).copied() else {
                break;
            };
            for way in here {
                let Way {
                    y,
                    demerits: so_far,
                    ..
                } = ways[way];
                let (room, y) = match way {
                    0 => (available, y),
                    _ => self.room_at(&mut bands, y, stop.first, text)?,
                };
                let below = match self.floats.next_bottom(y + height) {
                    Some(_) => y + height,
                    None => f64::INFINITY,
                };
                let ends = stops.stops.iter().enumerate().skip(begin + 1);
                for (count, (end, to)) in ends.enumerate() {
                    steps += 1;
                    let natural = to.along - stop.along - stop.gained - to.trailing;
                    let natural = natural - stop.past(to, room);
                    if natural > room.width + EPSILON {
                        break;
                    }
                    if count >= MOST_ON_A_LINE {
                        self.charge(steps)?;
                        return Ok(None);
                    }
                    let slack = room.width - natural - to.hyphen.unwrap_or(0.0);
                    if slack < -EPSILON {
                        continue;
                    }
                    let penalty = if to.hyphen.is_some() { HYPHEN } else { 0.0 };
                    let spaces = (to.spaces - stop.spaces - to.trailing).max(0.0);
                    let stretch = match is_justified {
                        true => (spaces / 2.0).max(least),
                        false => ragged,
                    };
                    let mut own = match end == last && stops.ends {
                        true => demerits(0.0, 0.0),
                        false => demerits(badness(slack, stretch), penalty),
                    };
                    if stop.hyphen.is_some() && to.hyphen.is_some() {
                        own += HYPHENS;
                    }
                    let next = Way {
                        stop: end,
                        y: below,
                        demerits: so_far + own,
                        before: way,
                        room,
                    };
                    let Some(others) = at.get_mut(end) else {
                        break;
                    };
                    let same = others.iter().find(|other| ways[**other].y == below);
                    match same {
                        Some(&other) if next.demerits < ways[other].demerits => ways[other] = next,
                        Some(_) => {}
                        None if others.len() >= MOST_PLACES => {
                            self.charge(steps)?;
                            return Ok(None);
                        }
                        None => {
                            others.push(ways.len());
                            ways.push(next);
                        }
                    }
                }
            }
        }
        self.charge(steps)?;
        let arrived = at.get(last).map_or(&[][..], Vec::as_slice).iter();
        let least = arrived.copied().reduce(|least, other| {
            match ways[other].demerits < ways[least].demerits {
                true => other,
                false => least,
            }
        });
        let mut lines = Vec::new();
        let mut way = least.unwrap_or(0);
        while way != 0 {
            let Way {
                stop, before, room, ..
            } = ways[way];
            lines.push(Chosen {
                from: ways[before].stop,
                to: stop,
                room,
            });
            way = before;
        }
        Ok(Some(lines).filter(|lines| !lines.is_empty()))
    }

    /// Charges the break budget for so many lines looked at: one for [`LOOKS`] of them, for
    /// each is a few additions where a character's own charge is for more.
    fn charge(&mut self, steps: usize) -> Result<(), Refusal> {
        #[cfg(test)]
        LOOKED.with(|looked| looked.set(looked.get() + steps));
        self.budget.spend_breaks(steps / LOOKS)
    }

    /// The measure of a line that would begin `y` down the flow with a piece `word` wide, and
    /// where that is once the line is under the floats that leave it no room, as
    /// [`Builder::beside`] has it.
    fn room_at(
        &mut self,
        bands: &mut BTreeMap<u64, (Room, Option<f64>)>,
        mut y: f64,
        word: f64,
        text: &Context<'_>,
    ) -> Result<(Room, f64), Refusal> {
        let place = (text.left, text.width);
        let room_of = |line| text.edges.room(line, place, (0.0, text.rtl));
        if y == f64::INFINITY || self.floats.is_empty() {
            return Ok((room_of(place), y));
        }
        let height = text.container.line_height.max(0.0);
        let (left, right) = (text.left, text.left + text.width);
        loop {
            let (room, next) = match bands.get(&y.to_bits()) {
                Some(band) => *band,
                None => {
                    self.budget.spend_layout(3 * self.floats.len())?;
                    let (from, to) = self.floats.band(y, y + height, left, right);
                    let room = room_of((from, (to - from).max(0.0)));
                    let band = (room, self.floats.next_bottom(y));
                    bands.insert(y.to_bits(), band);
                    band
                }
            };
            match next {
                Some(next) if word > room.width + EPSILON => y = next,
                _ => return Ok((room, y)),
            }
        }
    }
}
