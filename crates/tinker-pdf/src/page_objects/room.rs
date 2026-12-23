//! The room the lines of a paragraph have: the box they stand in, and what more of the page
//! there is for them (`docs/design/text-editing.md`, "What fits").

use super::blocks::first_words;
use super::compared::Line;
use super::edges::{both, Frame};
use super::paragraph::Found;
use crate::Quad;

/// How far out of its room something may stand and not be seen to, in ems.
pub(super) const GIVE_EMS: f64 = 0.01;

/// From where to where something goes, along the lines as they read or across them.
type Reach = (f64, f64);

/// One side of an area, between two corners that follow one another: where each is along the
/// lines as they read, and across them.
#[derive(Clone, Copy, Debug)]
struct Side {
    from: (f64, f64),
    to: (f64, f64),
    /// Whether the area is on the left of the way from the one to the other.
    is_left: bool,
}

impl Side {
    /// What of `reach`, along a line at `across`, is on the one hand of it that the area is.
    fn leaves(&self, across: f64, (least, greatest): Reach) -> Option<Reach> {
        let (wide, tall) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let up = across - self.from.1;
        if tall == 0.0 {
            let is_there = (wide * up >= 0.0) == self.is_left;
            return is_there.then_some((least, greatest));
        }
        let at = self.from.0 + wide * up / tall;
        let left = match (tall > 0.0) == self.is_left {
            true => (least, greatest.min(at)),
            false => (least.max(at), greatest),
        };
        (left.0 <= left.1).then_some(left)
    }
}

/// The sides of the area whose corners go round it as `corners` do, by where each is along
/// the lines as they read and across them; none of one that has no inside.
fn sides(corners: [(f64, f64); 4]) -> Vec<Side> {
    let [first, second, third, fourth] = corners;
    let pairs = corners.into_iter().zip([second, third, fourth, first]);
    // Twice what it covers, less than nothing where it is walked clockwise.
    let covers: f64 = pairs.clone().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    if !covers.is_finite() || covers == 0.0 {
        return Vec::new();
    }
    let sides = pairs.map(|(from, to)| Side {
        from,
        to,
        is_left: covers > 0.0,
    });
    sides.collect()
}

/// How much further on the lines of a paragraph could go and still end where they do, the
/// next word of each having no room on it: what they tell of how wide they may be.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spare {
    /// The furthest any may end, where they all begin at one place; the least any may begin
    /// at, where they end at one; and how wide it may be.
    pub(super) ends: f64,
    pub(super) begins: f64,
    pub(super) wide: f64,
}

impl Spare {
    /// That of `lines`, those of `found` as they read.
    fn of(found: &Found, lines: &[Line]) -> Spare {
        let mut out = Spare {
            ends: f64::INFINITY,
            begins: f64::NEG_INFINITY,
            wide: f64::INFINITY,
        };
        let next = found.lines.iter().skip(1);
        for (number, (line, (next, reading))) in lines.iter().zip(next).enumerate() {
            if line.is_ended || line.shows.is_none() {
                continue;
            }
            // What came next would have taken the place of the hyphen.
            let hyphen = line.hyphen.and_then(|unit| found.unit((number, unit)));
            let hyphen = hyphen.map_or(0.0, |(stretch, unit)| {
                let (from, to) = stretch.room(unit);
                to - from
            });
            let more = line.apart + first_words(next, reading, 1) - hyphen;
            let more = more - GIVE_EMS * next.baseline.tall;
            if more > 0.0 {
                out.ends = out.ends.min(line.to + more);
                out.begins = out.begins.max(line.from - more);
                out.wide = out.wide.min(line.to - line.from + more);
            }
        }
        out
    }
}

/// The room the lines of a paragraph have that is set anew.
pub(super) struct Room {
    /// From where to where the paragraph's own box goes along its lines, how many of them
    /// stand in it, and where it ends across them.
    pub(super) own: Reach,
    lines: usize,
    foot: f64,
    /// The sides of what more there is; none of an area that has no inside.
    area: Vec<Side>,
    pub(super) spare: Spare,
}

impl Room {
    /// That of the paragraph read from `found`, whose lines are `lines` and set in `frame`,
    /// and of `area` beside it.
    pub(super) fn of(found: &Found, frame: &Frame, lines: &[Line], area: Option<&Quad>) -> Room {
        let on = frame.lines.first().map(|first| first.baseline);
        let area = on.zip(area).map(|(on, area)| {
            sides([area.ul, area.ur, area.lr, area.ll].map(|corner| {
                let along = on.at(corner);
                (if frame.rtl { -along } else { along }, on.off(corner))
            }))
        });
        Room {
            own: match frame.rtl {
                true => (-frame.to, -frame.from),
                false => (frame.from, frame.to),
            },
            lines: frame.lines.len(),
            foot: frame.lines.last().map_or(0.0, |last| last.across().0),
            area: area.unwrap_or_default(),
            spare: Spare::of(found, lines),
        }
    }

    /// From where to where the line `number` may go, which goes from `under` to `over` across
    /// the lines; `None` where there is no room for one.
    pub(super) fn of_line(&self, number: usize, (under, over): Reach) -> Option<Reach> {
        let is_own = number < self.lines;
        // What of it stands beside the last line is in the box.
        let over = if is_own { over } else { over.min(self.foot) };
        let give = GIVE_EMS * (over - under);
        let all = (f64::NEG_INFINITY, f64::INFINITY);
        let mut more = (!self.area.is_empty()).then_some(all);
        for side in &self.area {
            for across in [under + give, over - give] {
                more = more.and_then(|more| side.leaves(across, more));
            }
        }
        match (is_own, more) {
            (true, Some(more)) if more.0 <= self.own.1 && more.1 >= self.own.0 => {
                Some(both(self.own, more))
            }
            (true, _) => Some(self.own),
            (false, more) => more,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The room of a paragraph of `lines` lines ten apart, the first at 100, from 20 to 80
    /// along them, and of the area with `corners` beside it.
    fn room(lines: usize, corners: [(f64, f64); 4]) -> Room {
        Room {
            own: (20.0, 80.0),
            lines,
            foot: 98.0 - 10.0 * (lines - 1) as f64,
            area: sides(corners),
            spare: Spare {
                ends: f64::INFINITY,
                begins: f64::NEG_INFINITY,
                wide: f64::INFINITY,
            },
        }
    }

    /// The line `number` of it, an em of which is ten.
    fn line(room: &Room, number: usize) -> Option<Reach> {
        let at = 100.0 - 10.0 * number as f64;
        let to_thousandths = |at: f64| (at * 1e3).round() / 1e3;
        let line = room.of_line(number, (at - 2.0, at + 8.0));
        line.map(|(from, to)| (to_thousandths(from), to_thousandths(to)))
    }

    /// A line has the box and the area together where the two meet, whichever way round the
    /// area's corners are, and past the box what is inside the area from its foot to its
    /// head: of one that is turned as much as is there at both.
    #[test]
    fn a_line_has_the_box_and_the_area_beside_it() {
        // From the box's foot down, for two lines more, and further on than that.
        let below = [(20.0, 88.0), (120.0, 88.0), (120.0, 68.0), (20.0, 68.0)];
        let mut other_way = below;
        other_way.reverse();
        for corners in [below, other_way] {
            let room = room(2, corners);
            let lines: Vec<Option<Reach>> = (0..5).map(|number| line(&room, number)).collect();
            let own = Some((20.0, 80.0));
            let more = Some((20.0, 120.0));
            assert_eq!(lines, [own, own, more, more, None]);
        }
        // Beside the box, and apart from it.
        let beside = [(70.0, 200.0), (150.0, 200.0), (150.0, 0.0), (70.0, 0.0)];
        assert_eq!(line(&room(1, beside), 0), Some((20.0, 150.0)));
        assert_eq!(line(&room(1, beside), 1), Some((70.0, 150.0)));
        let apart = beside.map(|(x, y)| (x + 20.0, y));
        assert_eq!(line(&room(1, apart), 0), Some((20.0, 80.0)));
        // Turned: a line has what its head and its foot both have, here as far either way as
        // the foot is above the lowest corner.
        let turned = [(50.0, 200.0), (150.0, 100.0), (50.0, 0.0), (-50.0, 100.0)];
        assert_eq!(line(&room(1, turned), 3), Some((-18.1, 118.1)));
    }

    /// An area without an inside is none, and one whose corners do not go round it has no more
    /// room than is inside of all its sides.
    #[test]
    fn what_has_no_inside_has_no_room() {
        let flat = [(0.0, 50.0), (100.0, 50.0), (200.0, 50.0), (300.0, 50.0)];
        assert_eq!(line(&room(1, flat), 5), None);
        let crossed = [(0.0, 100.0), (100.0, 0.0), (100.0, 100.0), (0.0, 0.0)];
        assert_eq!(line(&room(1, crossed), 5), None);
    }
}
