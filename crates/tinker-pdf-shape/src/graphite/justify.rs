//! The justification routine: which slots of a justified line are widened
//! or narrowed, and by how much.
//!
//! `docs/design/shaping.md`, *Justification*, is the reading this follows.
//! The GDL leaves the routine to the application: once the substitution
//! passes and the bidi pass have run, it "sets the `justify.width` attribute
//! for each stretchable or shrinkable glyph to the desired amount of
//! adjustment", and the justification and positioning passes then turn each
//! width into wider glyphs, kashidas or kerning. What each slot can take is
//! the face's to say, at up to four levels: its stretch or its shrink, the
//! step a change of it is a multiple of, and its weight against its
//! neighbours'.
//!
//! # One level at a time
//!
//! The levels are tried from 1 to 3, "where in general the higher level
//! represents the more extreme or invasive approach", and then 0, the
//! "emergency level". The first at which the slots take the whole width is
//! the one used, and where none is, the one that takes the most, the
//! earlier on a tie. A description that states no level has the one the
//! manual gives every face at level 0 ([`WHITE_SPACE_GAIN`]).
//!
//! # Integers, and never more than was asked
//!
//! Every part is a whole number of font units, no slot's is more than it
//! can take, and together they are never more than the width
//! ([`share`]). A slot's part is a share by weight of what the slots that
//! can take no more have left, so the work is a sort and a pass over the
//! slots, whatever the face states.
//!
//! # A line of several runs
//!
//! A line set in several faces, sizes or styles is several runs, each with a
//! stream of its own, and is justified as one would be: every run says what
//! its glyphs can take ([`Stretch`]), the line's width is shared over them
//! all by the same rule and at one level ([`share_line`]), and each run is
//! then justified by what its own are due, at that level and no other.

use core::ops::Range;

use super::machine::{JustifyAttribute, Reads, SlotAttribute, JUSTIFY_LEVELS};
use super::{pass, Refusal, Slots};
use crate::bidi;

/// How many times its advance white space gains at the most where a
/// description states no level: "the capacity to stretch white space up to
/// 100 times its natural width".
const WHITE_SPACE_GAIN: i64 = 99;

/// What part of its advance white space loses at the most there: "and
/// shrink it to 75%".
const WHITE_SPACE_LOSS: i64 = 4;

/// The levels, in the order they are tried.
const ORDER: [u8; 4] = [1, 2, 3, 0];

/// What the routine gave a run's slots, to be turned into a wider or a
/// narrower run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Given {
    /// Widths at a level the description states: its passes account for
    /// them.
    Level,
    /// Widths of the white space every face has, at a description that
    /// states no level: what its passes leave of them is added to the
    /// slots' advances ([`widen`]).
    WhiteSpace,
}

/// A slot that can take some of a line's width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Candidate {
    /// Its stream index.
    at: usize,
    /// The most it can take: more than 0, and a whole number of its steps.
    most: i64,
    /// What it takes is a multiple of: 1 where the face states no step for
    /// the way the line goes.
    step: i64,
    /// Its weight, 1 to 255.
    weight: i64,
}

/// Gives the slots of `slots` that stand for text within `within` their
/// parts of `width`, positive to widen them and negative to narrow them, as
/// `justify.width` at the level that takes it — the level of `rank`
/// ([`Stretch::rank`]) where one is given, and the first that takes the
/// whole width where none is; `None`, and the stream as it was, where no
/// slot can take any. `mapped` is the text the stream was made from
/// ([`super::shape_run`]), which says which slots are white space where the
/// description states no level.
pub(crate) fn give(
    slots: &mut Slots<'_>,
    mapped: &[(u16, char, u32)],
    width: i32,
    within: &Range<usize>,
    rank: Option<u8>,
    refusals: &mut Vec<Refusal>,
) -> Option<Given> {
    let asked = i64::from(width).abs();
    let sign = i64::from(width.signum());
    let own = standing_within(slots, within);
    let stated = slots.face().description.levels.len();
    let mut best: (u8, Vec<(usize, i64)>, i64) = (0, Vec::new(), 0);
    for (at, level) in levels(stated) {
        if rank.is_some_and(|rank| rank != at) {
            continue;
        }
        let found = if stated == 0 {
            white_space(slots, mapped, &own, width > 0, refusals)
        } else {
            candidates(slots, &own, level, width > 0, refusals)
        };
        let parts = taken(&found, asked);
        let total = parts.iter().map(|(_, part)| part).sum();
        if total > best.2 {
            best = (level, parts, total);
        }
        if total == asked {
            break;
        }
    }
    let (level, parts, _) = best;
    if parts.is_empty() {
        return None;
    }
    for (at, part) in parts {
        // A part is at most the width asked for, so its sign fits an `i32`.
        let part = i32::try_from(part * sign).unwrap_or(0);
        slots.set_width(at, level, part);
    }
    Some(if stated == 0 {
        Given::WhiteSpace
    } else {
        Given::Level
    })
}

/// The slots whose cluster falls within `within`, by stream index.
fn standing_within(slots: &Slots<'_>, within: &Range<usize>) -> Vec<usize> {
    slots
        .clusters()
        .into_iter()
        .enumerate()
        .filter(|(_, cluster)| {
            usize::try_from(*cluster).is_ok_and(|cluster| within.contains(&cluster))
        })
        .map(|(at, _)| at)
        .collect()
}

/// The levels of a description that states `stated` of them, each with its
/// rank: its place in the order they are tried. One that states none has
/// level 0 alone, its white space's.
fn levels(stated: usize) -> impl Iterator<Item = (u8, u8)> {
    debug_assert_eq!(ORDER.len(), usize::from(JUSTIFY_LEVELS));
    let own = ORDER
        .into_iter()
        .filter(move |level| usize::from(*level) < stated.max(1));
    (0u8..).zip(own)
}

/// What one glyph of a run can take of a line that is widened, as a level
/// of its face states it (`crate::Shaper::stretches`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// Which of its face's levels states it: the level's place in the order
    /// they are tried, from 0.
    pub rank: u8,
    /// The most it can take: more than 0, in the face's units.
    pub most: i64,
    /// Its weight against the line's other glyphs, from 1 to 255.
    pub weight: i64,
}

/// What the slots of `slots` that stand for text within `within` can take of
/// a line that is widened, at every level the description states, in the
/// order the levels are tried and each level's in logical order; nothing
/// where it states none.
pub(crate) fn stretches(
    slots: &Slots<'_>,
    within: &Range<usize>,
    refusals: &mut Vec<Refusal>,
) -> Vec<Stretch> {
    let own = standing_within(slots, within);
    let stated = slots.face().description.levels.len();
    let mut found = Vec::new();
    for (rank, level) in levels(stated).filter(|_| stated > 0) {
        let slots = candidates(slots, &own, level, true, refusals);
        found.extend(slots.iter().map(|slot| Stretch {
            rank,
            most: slot.most,
            weight: slot.weight,
        }));
    }
    found
}

/// How much of a justified line's `width` each of several runs of it is due,
/// each given as the stretches of its glyphs, and the rank of the level the
/// line is justified at ([`Stretch::rank`]), which each run is then
/// justified at (`crate::Shaper::justify_at`): what the runs' glyphs would
/// be given were the line one run, but for their steps, which each run
/// rounds to on its own. The levels are tried in their order, as in a run
/// (`docs/design/shaping.md`, *Graphite's levels*), and the parts come to no
/// more than `width`.
///
/// The widths may be in any unit, so long as it is one: a line of several
/// faces and sizes is shared by scaling each run's stretches to it.
#[must_use]
pub fn share_line(runs: &[Vec<Stretch>], width: i64) -> (u8, Vec<i64>) {
    let mut best = (0u8, vec![0i64; runs.len()]);
    let mut most = 0i64;
    let last = runs.iter().flatten().map(|slot| slot.rank).max();
    for rank in last.into_iter().flat_map(|last| 0..=last) {
        // Whose each slot is, and its room, which is never more than the line.
        let mut owners = Vec::new();
        let mut slots = Vec::new();
        for (at, run) in runs.iter().enumerate() {
            for slot in run.iter().filter(|slot| slot.rank == rank) {
                if slot.most > 0 && slot.weight > 0 {
                    owners.push(at);
                    slots.push((slot.most.min(width), slot.weight));
                }
            }
        }
        let room = slots
            .iter()
            .fold(0i64, |room, slot| room.saturating_add(slot.0));
        if room.min(width) > most {
            most = room.min(width);
            let mut due = vec![0i64; runs.len()];
            for (at, part) in owners.into_iter().zip(fill(&slots, width).parts) {
                due[at] += part;
            }
            best = (rank, due);
        }
        if most >= width {
            break;
        }
    }
    best
}

/// Adds what the passes left of the width each white-space slot was given to
/// its advance, which is how a face that states no level is justified.
pub(crate) fn widen(slots: &mut Slots<'_>) {
    let width = SlotAttribute::Justify(0, JustifyAttribute::Width);
    for at in 0..slots.len() {
        let left = slots.slot_attribute(at, width, 0).unwrap_or(0);
        if left != 0 {
            slots.kern(at, left);
            slots.set_width(at, 0, 0);
        }
    }
}

/// The slots of `own` that can take some of a line's width at `level`,
/// widened or narrowed: each with what its face, or a rule, says of it.
fn candidates(
    slots: &Slots<'_>,
    own: &[usize],
    level: u8,
    widens: bool,
    refusals: &mut Vec<Refusal>,
) -> Vec<Candidate> {
    let mut read = |at: usize, attribute: JustifyAttribute| match slots.slot_attribute(
        at,
        SlotAttribute::Justify(level, attribute),
        0,
    ) {
        Ok(value) => i64::from(value),
        Err(refusal) => {
            pass::refuse(refusals, refusal);
            0
        }
    };
    let reach = if widens {
        JustifyAttribute::Stretch
    } else {
        JustifyAttribute::Shrink
    };
    let mut found = Vec::new();
    for &at in own {
        let most = read(at, reach);
        if most <= 0 {
            continue;
        }
        let weight = read(at, JustifyAttribute::Weight).clamp(0, 255);
        // "If the step value is positive it applies when stretching, and if
        // negative, it applies when shrinking."
        let step = read(at, JustifyAttribute::Step);
        let step = if widens { step } else { -step }.max(1);
        let most = most - most % step;
        if most > 0 && weight > 0 {
            found.push(Candidate {
                at,
                most,
                step,
                weight,
            });
        }
    }
    found
}

/// The white space of `own` as a description that states no level has it
/// justified: every slot that stands for white space alone, but those at
/// the range's end, which are "not part of the line's visible width".
fn white_space(
    slots: &Slots<'_>,
    mapped: &[(u16, char, u32)],
    own: &[usize],
    widens: bool,
    refusals: &mut Vec<Refusal>,
) -> Vec<Candidate> {
    // How many characters that are not white space come before each, so that
    // a slot is asked about in two reads however much text it stands for.
    let mut drawn = Vec::with_capacity(mapped.len() + 1);
    let mut count = 0usize;
    drawn.push(count);
    for (_, character, _) in mapped {
        count += usize::from(!bidi::is_white_space(*character));
        drawn.push(count);
    }
    let blank = |at: usize| {
        slots.slot(at).is_some_and(|slot| {
            let (first, last) = slot.characters();
            let (first, last) = (first.min(last), first.max(last));
            let from = mapped.partition_point(|(_, _, offset)| *offset < first);
            let to = mapped.partition_point(|(_, _, offset)| *offset <= last);
            from < to && drawn.get(from) == drawn.get(to)
        })
    };
    let end = own.iter().rposition(|at| !blank(*at)).unwrap_or(0);
    let mut found = Vec::new();
    for &at in own.iter().take(end).filter(|at| blank(**at)) {
        let advance = match slots.slot_attribute(at, SlotAttribute::AdvanceX, 0) {
            Ok(advance) => i64::from(advance),
            Err(refusal) => {
                pass::refuse(refusals, refusal);
                continue;
            }
        };
        let most = if widens {
            advance.saturating_mul(WHITE_SPACE_GAIN)
        } else {
            advance / WHITE_SPACE_LOSS
        };
        if most > 0 {
            found.push(Candidate {
                at,
                most,
                step: 1,
                weight: 1,
            });
        }
    }
    found
}

/// What each of `slots` takes of `width`, by stream index, those that take
/// nothing left out.
fn taken(slots: &[Candidate], width: i64) -> Vec<(usize, i64)> {
    slots
        .iter()
        .zip(share(slots, width))
        .map(|(slot, part)| (slot.at, part))
        .filter(|(_, part)| *part > 0)
        .collect()
}

/// `width` shared over `slots`: each its share by weight, no more than it
/// can take and a whole number of its steps, and together no more than
/// `width`.
///
/// Where the slots can take no more than `width` between them, each takes
/// all it can. Otherwise each is due its share by weight of what is left
/// once the slots that can take less than theirs are full. A slot with a
/// step takes the whole steps in its share, and the slots with none share
/// the rest, to the unit. What those have no room for the slots with a step
/// take: one step each, the slot furthest below its share first, and then as
/// many as are wanted, each only where it fits in what the slots with none
/// would share. So a line comes out as wide as was asked wherever a slot
/// with no step can take up the rounding. Slots alike in all that are taken
/// in logical order.
fn share(slots: &[Candidate], width: i64) -> Vec<i64> {
    let all: Vec<(i64, i64)> = slots.iter().map(|slot| (slot.most, slot.weight)).collect();
    let Fill {
        mut parts,
        left: over,
        weights,
    } = fill(&all, width);
    let (loose, mut stepped): (Vec<usize>, Vec<usize>) =
        (0..slots.len()).partition(|at| slots[*at].step == 1);
    for &at in &stepped {
        parts[at] -= parts[at] % slots[at].step;
    }
    // What is left for the slots with no step, and the most they can take.
    let mut left = width - stepped.iter().map(|at| parts[*at]).sum::<i64>();
    let room: i64 = loose.iter().map(|at| slots[*at].most).sum();
    // How far a slot is below its share, in parts of a unit as many as the
    // weights the shares were taken of.
    let short = |at: usize| {
        i128::from(over) * i128::from(slots[at].weight)
            - i128::from(parts[at]) * i128::from(weights)
    };
    crate::sort::by(&mut stepped, |a, b| short(*b).cmp(&short(*a)));
    for steps in [1, i64::MAX] {
        for &at in &stepped {
            let step = slots[at].step;
            let wanted = ((left - room).max(0) + step - 1) / step;
            let fit = left.min(slots[at].most - parts[at]) / step;
            let more = wanted.min(fit).min(steps) * step;
            parts[at] += more;
            left -= more;
        }
    }
    let rooms: Vec<(i64, i64)> = loose.iter().map(|at| all[*at]).collect();
    let shares = fill(&rooms, left).parts;
    left -= shares.iter().sum::<i64>();
    for (at, share) in loose.into_iter().zip(shares) {
        // Fewer units are left than there are slots with room for one.
        let unit = i64::from(left > 0 && share < slots[at].most);
        parts[at] = share + unit;
        left -= unit;
    }
    parts
}

/// A width shared by weight over slots that each have so much room.
struct Fill {
    /// What each takes.
    parts: Vec<i64>,
    /// What the slots that were not filled shared.
    left: i64,
    /// And their weights, summed.
    weights: i64,
}

/// `width` shared over slots of `(room, weight)`: each its share by weight,
/// rounded down, of what is left once the slots whose room is less than
/// theirs are filled. The slots are taken in the order they fill in, the
/// room of each unit of weight, so each is looked at once.
fn fill(slots: &[(i64, i64)], width: i64) -> Fill {
    let product = |a: i64, b: i64| i128::from(a) * i128::from(b);
    let mut order: Vec<usize> = (0..slots.len()).collect();
    crate::sort::by(&mut order, |a, b| {
        product(slots[*a].0, slots[*b].1).cmp(&product(slots[*b].0, slots[*a].1))
    });
    let mut parts = vec![0i64; slots.len()];
    let mut left = width;
    let mut weights: i64 = slots.iter().map(|(_, weight)| weight).sum();
    let mut sharing = order.as_slice();
    while let Some((&at, rest)) = sharing.split_first() {
        let (room, weight) = slots[at];
        if product(room, weights) > product(left, weight) {
            break;
        }
        parts[at] = room;
        left -= room;
        weights -= weight;
        sharing = rest;
    }
    for &at in sharing {
        let share = product(left, slots[at].1) / i128::from(weights);
        // No more than `left`, an `i64`.
        parts[at] = i64::try_from(share).unwrap_or(0);
    }
    Fill {
        parts,
        left,
        weights,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sequence of numbers that is the same on every run, each below its
    /// bound.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, bound: i64) -> i64 {
            // A linear congruential step; its high bits are the ones used.
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            i64::try_from(self.0 >> 33).unwrap() % bound
        }
    }

    /// `slots` slots of steps drawn from `steps`.
    fn drawn(numbers: &mut Numbers, slots: i64, steps: &[i64]) -> Vec<Candidate> {
        (0..slots)
            .map(|at| {
                let which = numbers.below(i64::try_from(steps.len()).unwrap());
                let step = steps[usize::try_from(which).unwrap()];
                let most = match step {
                    1 => 1 + numbers.below(400),
                    _ => step * (1 + numbers.below(5)),
                };
                let weight = match numbers.below(4) {
                    0 => 255,
                    1 => 1 + numbers.below(12),
                    _ => 1,
                };
                Candidate {
                    at: usize::try_from(at).unwrap(),
                    most,
                    step,
                    weight,
                }
            })
            .collect()
    }

    /// `fill` is the shares worked out the long way: every slot whose share
    /// of what is left is at least its room is filled, and the shares taken
    /// again, until none is.
    #[test]
    fn a_width_fills_the_slots_whose_share_is_more_than_their_room() {
        let mut numbers = Numbers(1);
        for _ in 0..4_000 {
            let count = numbers.below(9);
            let slots: Vec<(i64, i64)> = drawn(&mut numbers, count, &[1])
                .iter()
                .map(|slot| (slot.most, slot.weight))
                .collect();
            let width = numbers.below(2_500);
            let mut parts = vec![0; slots.len()];
            let mut sharing: Vec<usize> = (0..slots.len()).collect();
            let mut left = width;
            let weights = loop {
                let weights: i64 = sharing.iter().map(|at| slots[*at].1).sum();
                let (full, open): (Vec<usize>, Vec<usize>) = sharing
                    .iter()
                    .partition(|at| slots[**at].0 * weights <= left * slots[**at].1);
                if full.is_empty() {
                    break weights;
                }
                for at in full {
                    parts[at] = slots[at].0;
                    left -= slots[at].0;
                }
                sharing = open;
            };
            for at in sharing {
                parts[at] = left * slots[at].1 / weights;
            }
            let filled = fill(&slots, width);
            assert_eq!(filled.parts, parts, "{width} over {slots:?}");
            assert_eq!((filled.left, filled.weights), (left, weights));
        }
    }

    /// Every part is a whole number of its slot's steps and no more than the
    /// slot can take, and together they are as wide as the slots allow and no
    /// wider: where the steps are of one size, the widest of every number of
    /// them that fits with what the slots with none take of the rest.
    #[test]
    fn a_shared_width_is_whole_steps_and_as_wide_as_the_slots_allow() {
        let mut numbers = Numbers(2);
        for round in 0..6_000 {
            let steps: &[i64] = match round % 3 {
                0 => &[1],
                1 => &[1, 70],
                _ => &[70],
            };
            let count = numbers.below(9);
            let slots = drawn(&mut numbers, count, steps);
            let width = 1 + numbers.below(3_000);
            let parts = share(&slots, width);
            for (slot, part) in slots.iter().zip(&parts) {
                assert!((0..=slot.most).contains(part), "{part} of {slot:?}");
                assert_eq!(part % slot.step, 0, "{part} of {slot:?}");
            }
            let of = |stepped: bool| {
                slots
                    .iter()
                    .filter(move |slot| (slot.step > 1) == stepped)
                    .map(|slot| slot.most)
                    .sum::<i64>()
            };
            let widest = (0..=of(true) / 70)
                .map(|count| count * 70)
                .filter(|stepped| *stepped <= width)
                .map(|stepped| stepped + (width - stepped).min(of(false)))
                .max();
            let total: i64 = parts.iter().sum();
            assert_eq!(Some(total), widest, "{width} over {slots:?}");
        }
    }

    /// Steps of several sizes: never wider than was asked, and the whole of
    /// it wherever the slots with no step have room for the largest step
    /// there is.
    #[test]
    fn steps_of_several_sizes_never_pass_the_width() {
        let mut numbers = Numbers(3);
        let mut whole = 0;
        for _ in 0..6_000 {
            let count = numbers.below(9);
            let slots = drawn(&mut numbers, count, &[1, 30, 70, 110]);
            let width = 1 + numbers.below(3_000);
            let parts = share(&slots, width);
            for (slot, part) in slots.iter().zip(&parts) {
                assert!((0..=slot.most).contains(part), "{part} of {slot:?}");
                assert_eq!(part % slot.step, 0, "{part} of {slot:?}");
            }
            let total: i64 = parts.iter().sum();
            let all: i64 = slots.iter().map(|slot| slot.most).sum();
            let loose: i64 = slots
                .iter()
                .filter(|slot| slot.step == 1)
                .map(|slot| slot.most)
                .sum();
            assert!(total <= width.min(all), "{total} of {width} over {slots:?}");
            if loose >= 110 {
                assert_eq!(total, width.min(all), "{width} over {slots:?}");
                whole += 1;
            }
        }
        assert!(whole > 1_000, "{whole} lines had the room");
    }

    /// A line cut into runs is shared as the line whole: each run is due what
    /// its glyphs are, to the rounding of a unit a glyph, whichever level
    /// takes the width.
    #[test]
    fn several_runs_share_a_line_as_one_would() {
        let mut numbers = Numbers(4);
        for _ in 0..4_000 {
            let mut runs: Vec<Vec<Stretch>> = Vec::new();
            for _ in 0..1 + numbers.below(4) {
                let mut run = Vec::new();
                for rank in 0..3 {
                    let count = numbers.below(5);
                    let slots = drawn(&mut numbers, count, &[1]);
                    run.extend(slots.iter().map(|slot| Stretch {
                        rank,
                        // Parts of a unit fine enough that rounding is seen
                        // to be rounding.
                        most: slot.most * 1_000,
                        weight: slot.weight,
                    }));
                }
                runs.push(run);
            }
            let width = (1 + numbers.below(3_000)) * 1_000;
            let whole: Vec<Stretch> = runs.iter().flatten().copied().collect();
            let (rank, due) = share_line(&runs, width);
            let total: i64 = due.iter().sum();
            // The levels as one run tries them.
            let rooms = [0u8, 1, 2].map(|rank| {
                let rooms = whole.iter().filter(|slot| slot.rank == rank);
                rooms.map(|slot| slot.most).sum::<i64>()
            });
            let level = rooms
                .iter()
                .position(|room| *room >= width)
                .or_else(|| (0..3).rev().max_by_key(|rank| rooms[*rank]))
                .unwrap();
            let slack = i64::try_from(whole.len()).unwrap();
            let takes = rooms[level].min(width);
            assert!(total <= takes && total + slack >= takes, "{total}");
            assert_eq!(usize::from(rank), level, "{rooms:?} for {width}");
            // And each run what its own glyphs would be given.
            let at_level = |run: &[Stretch]| -> Vec<(i64, i64)> {
                run.iter()
                    .filter(|slot| slot.rank == rank)
                    .map(|slot| (slot.most, slot.weight))
                    .collect()
            };
            let mut parts = fill(&at_level(&whole), width).parts.into_iter();
            for (run, due) in runs.iter().zip(due) {
                let own: i64 = parts.by_ref().take(at_level(run).len()).sum();
                assert!((own - due).abs() <= slack, "{own} and {due}");
            }
        }
    }

    /// A line shares nothing it has not got, among runs that can take none
    /// or among no runs at all, and the widest stretches there are do not
    /// wrap.
    #[test]
    fn a_line_with_nothing_to_share_shares_nothing() {
        let widest = Stretch {
            rank: 0,
            most: i64::MAX,
            weight: 255,
        };
        assert_eq!(share_line(&[], 100), (0, vec![]));
        assert_eq!(share_line(&[vec![], vec![]], 100), (0, vec![0, 0]));
        assert_eq!(share_line(&[vec![widest]], 0), (0, vec![0]));
        assert_eq!(share_line(&[vec![widest]], -100), (0, vec![0]));
        assert_eq!(
            share_line(&[vec![widest], vec![widest; 3]], 100),
            (0, vec![25, 75])
        );
        let none = Stretch { most: -5, ..widest };
        let weightless = Stretch {
            weight: 0,
            ..widest
        };
        let last = Stretch { rank: 3, ..widest };
        assert_eq!(
            share_line(&[vec![none], vec![weightless], vec![last]], 100),
            (3, vec![0, 0, 100])
        );
        assert_eq!(
            share_line(&[vec![widest; 40], vec![widest; 40]], i64::MAX / 64),
            (0, vec![i64::MAX / 64 / 80 * 40; 2])
        );
    }

    /// The largest stretch a glyph can state and as many slots as a run
    /// holds, without wrapping.
    #[test]
    fn the_largest_stretches_are_shared_without_wrapping() {
        let slots: Vec<Candidate> = (0..1_000)
            .map(|at| Candidate {
                at,
                most: i64::from(i32::MAX) * WHITE_SPACE_GAIN,
                step: if at % 2 == 0 { 1 } else { 99 },
                weight: 255,
            })
            .collect();
        for width in [1, i64::from(i32::MAX), i64::from(i32::MIN).abs()] {
            assert_eq!(share(&slots, width).iter().sum::<i64>(), width);
        }
    }
}
