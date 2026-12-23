//! How a paragraph is set: its box, its leading, its word spacing and its
//! alignment, read from where its lines stand (`docs/design/text-editing.md`,
//! "Its box, its leading and its alignment").

use tinker_pdf_content::text::{FLUSH_EMS, INSERTED_SPACE_GAP};

use super::blocks::ended_early;
use super::paragraph::ideographic;
use super::stretch::{Baseline, Reading, Stood, Stretch, Unit};
use crate::{Alignment, Quad};

/// The step from a line to the next where there is one line alone, in ems.
const LEADING_EMS: f64 = 1.2;

/// How far the space between two words may be from that between two others, in
/// ems, and neither be stretched: a kern beside a space moves it by nearly as much.
pub(super) const KERNED_EMS: f64 = 0.06;

/// The same of what stands between two ideographs: no kern, and little where a line has
/// many of them.
pub(super) const TRACKED_EMS: f64 = 0.002;

/// How near two lines end that end at the very same place, and how far the space of a line
/// is from what it is by itself that was made to end there, in ems.
const EVEN_EMS: f64 = 0.01;

/// Where one line stands.
#[derive(Clone, Copy, Debug)]
pub(super) struct Edges {
    pub(super) baseline: Baseline,
    /// Where it begins along its baseline, and where it ends, the white space at
    /// the end of it not counted.
    pub(super) from: f64,
    pub(super) to: f64,
    /// The middle one of the spaces between its words.
    pub(super) space: Option<f64>,
    /// The middle one of what they are as wide as the font they are shown in has them.
    shown: Option<f64>,
    /// The middle one of what stands between two ideographs side by side.
    pub(super) tracking: Option<f64>,
}

impl Edges {
    /// Those of `line`, which reads as `reading`.
    pub(super) fn of(line: &Stretch, reading: &Reading) -> Edges {
        // White space that the text stated for a line leaves out is no more to be seen.
        let units = reading.units.iter();
        let units = units.filter(|unit| !(unit.text.is_empty() && line.shows_blank(unit)));
        let units: Vec<&Unit> = units.collect();
        let last = units.iter().rposition(|unit| !unit.is_blank());
        let shown = last.and_then(|last| units.get(..=last));
        let shown = shown.and_then(<[&Unit]>::split_last);
        let rooms = shown.into_iter().flat_map(|(last, before)| {
            let before = before.iter().map(|unit| line.room(unit));
            before.chain([line.room_at_end(last, reading.direction)])
        });
        let (from, to) = rooms.reduce(both).unwrap_or_else(|| {
            let first = line.glyphs.first().map_or(0.0, |glyph| glyph.from);
            (first, first)
        });

        let mut units: Vec<&Unit> = reading.units.iter().collect();
        crate::sort::by_key(&mut units, |unit| (unit.glyphs.start, unit.glyphs.end));
        let glyphs = |unit: &Unit| line.glyphs.get(unit.glyphs.clone()).unwrap_or_default();
        let shown = |before: &Unit, space: &Unit| {
            let [own] = glyphs(space) else {
                return None;
            };
            // The spacing after a glyph is on both sides of the space.
            let spacing = glyphs(before).last().map_or(0.0, Stood::spacing);
            let wide = own.to - own.from + 2.0 * spacing;
            let is_space = wide > INSERTED_SPACE_GAP * own.em && wide <= own.em;
            is_space.then_some(wide)
        };
        let spaces = units.windows(3).filter_map(|units| match units {
            [before, space, after] if !before.is_blank() && !after.is_blank() => {
                let one = matches!(&*space.text, " " | "\u{A0}");
                let apart = || line.room(after).0 - line.room(before).1;
                one.then(|| (apart(), shown(before, space)))
            }
            _ => None,
        });
        let (spaces, shown): (Vec<f64>, Vec<Option<f64>>) = spaces.unzip();
        let tracks = units.windows(2).filter_map(|units| match units {
            [before, after] if !before.is_blank() && !after.is_blank() => {
                let beside = [before.text.chars().next_back(), after.text.chars().next()];
                let both = beside.iter().all(|c| c.is_some_and(ideographic));
                both.then(|| line.room(after).0 - line.room(before).1)
            }
            _ => None,
        });
        Edges {
            baseline: line.baseline,
            from,
            to,
            space: middle(spaces),
            shown: middle(shown.into_iter().flatten().collect()),
            tracking: middle(tracks.collect()),
        }
    }

    /// Whether its words stand more than `give` ems further from each other or nearer than
    /// the first of `usual` has it, or its ideographs at all than the second does.
    fn is_stretched(&self, usual: (Option<f64>, Option<f64>), give: f64) -> bool {
        let off = |own: Option<f64>, usual: Option<f64>, give: f64| {
            let both = own.zip(usual);
            both.is_some_and(|(own, usual)| (own - usual).abs() > give * self.baseline.tall)
        };
        off(self.space, usual.0, give) || off(self.tracking, usual.1, TRACKED_EMS)
    }

    /// Whether it shows anything but white space.
    fn shows(&self) -> bool {
        self.to > self.from
    }

    /// Where it is read from and to: what reads from the right is measured back.
    pub(super) fn read(&self, rtl: bool) -> (f64, f64) {
        match rtl {
            true => (-self.to, -self.from),
            false => (self.from, self.to),
        }
    }

    /// From where to where across it an em box goes, as extraction has one: of a
    /// column, half an em either side of it.
    pub(super) fn across(&self) -> (f64, f64) {
        let Baseline { across, tall, .. } = self.baseline;
        match self.baseline.vertical {
            true => (across - 0.5 * tall, across + 0.5 * tall),
            false => (across - 0.2 * tall, across + 0.8 * tall),
        }
    }

    /// Its box.
    pub(super) fn area(&self) -> Quad {
        area(&self.baseline, (self.from, self.to), self.across())
    }
}

/// The box from `from` to `to` along `baseline`, and from `under` to `over` across
/// it. A column begins at the top of its box, and its right side is the one over it.
fn area(baseline: &Baseline, (from, to): (f64, f64), (under, over): (f64, f64)) -> Quad {
    let [first, second, third, fourth] =
        [(from, under), (to, under), (from, over), (to, over)].map(|at| baseline.point(at));
    match baseline.vertical {
        true => Quad {
            ul: first,
            ll: second,
            ur: third,
            lr: fourth,
        },
        false => Quad {
            ll: first,
            lr: second,
            ul: third,
            ur: fourth,
        },
    }
}

/// How a paragraph is set.
#[derive(Clone, Debug)]
pub(super) struct Frame {
    /// Where each of its lines stands, from the top down.
    pub(super) lines: Vec<Edges>,
    /// From where to where along the baselines its box goes.
    pub(super) from: f64,
    pub(super) to: f64,
    /// From one baseline to the next.
    pub(super) leading: f64,
    /// Between two words of a line nothing stretches, and between two ideographs of one.
    pub(super) space: Option<f64>,
    pub(super) tracking: Option<f64>,
    pub(super) alignment: Alignment,
    /// Whether it reads from right to left.
    pub(super) rtl: bool,
}

impl Frame {
    /// That of `lines`, each of which reads as the one of `readings` beside it, from right
    /// to left or not; `None` of none.
    pub(super) fn of(stretches: &[Stretch], readings: &[Reading], rtl: bool) -> Option<Frame> {
        let edges = stretches
            .iter()
            .zip(readings)
            .map(|(line, reading)| Edges::of(line, reading));
        let lines: Vec<Edges> = edges.collect();
        let numbered = lines.iter().enumerate();
        let numbered = numbered.filter(|(_, line)| line.shows());
        let (numbers, shown): (Vec<usize>, Vec<&Edges>) = numbered.unzip();
        let first = lines.first()?;
        let room = shown.iter().map(|line| (line.from, line.to));
        let (from, to) = room.reduce(both).unwrap_or((first.from, first.to));

        // A line drawn over another is no step.
        let steps = lines.windows(2).filter_map(|pair| match pair {
            [above, below] => {
                let step = above.baseline.across - below.baseline.across;
                (step > above.baseline.give(&below.baseline)).then_some(step)
            }
            _ => None,
        });
        let leading = middle(steps.collect()).unwrap_or(LEADING_EMS * first.baseline.tall);

        // What no line stretched is in the last of them, where it ends short of the
        // box; and where no line is stretched, in the usual one.
        let left = |line: &Edges| if rtl { line.from - from } else { to - line.to };
        let short = |line: &&Edges| left(line) > FLUSH_EMS * line.baseline.tall;
        let by_itself = by_itself(&shown, shown.last().copied().filter(short));
        let usual = |between: fn(&Edges) -> Option<f64>| {
            middle(shown.iter().filter_map(|line| between(line)).collect())
        };
        let ended = |at: usize| {
            let next = numbers.get(at + 1);
            let next = next.and_then(|next| Some((stretches.get(*next)?, readings.get(*next)?)));
            shown
                .get(at)
                .zip(next)
                .is_some_and(|(above, (below, reading))| {
                    ended_early(above, left(above), below, reading)
                })
        };
        let alignment = alignment(&shown, &ended, rtl, by_itself);
        let (space, tracking) = match alignment {
            Alignment::Justify => by_itself,
            _ => (usual(|line| line.space), usual(|line| line.tracking)),
        };
        Some(Frame {
            from,
            to,
            leading,
            space,
            tracking,
            alignment,
            rtl,
            lines,
        })
    }

    /// How much `line`, which is one of its or stands where one does, leaves free of the room
    /// they have at the end it is not held to.
    pub(super) fn left(&self, line: &Edges) -> f64 {
        let (least, greatest) = match self.rtl {
            true => (-self.to, -self.from),
            false => (self.from, self.to),
        };
        let (from, to) = line.read(self.rtl);
        match (self.alignment, self.rtl) {
            (Alignment::Justify, _) | (Alignment::Left, false) | (Alignment::Right, true) => {
                greatest - to
            }
            (Alignment::Center, _) => (greatest - to) + (from - least),
            _ => from - least,
        }
    }

    /// Of each of its `lines`, which read as `readings`, whether it ended though it had room
    /// for the first word of the next.
    pub(super) fn ended(&self, lines: &[Stretch], readings: &[Reading]) -> Vec<bool> {
        let next = lines.iter().zip(readings).skip(1);
        let had_room = self.lines.iter().zip(next);
        had_room
            .map(|(edges, (line, reading))| ended_early(edges, self.left(edges), line, reading))
            .collect()
    }

    /// The box, from an em box over the first baseline to one under the last.
    pub(super) fn area(&self) -> Option<Quad> {
        let (first, last) = (self.lines.first()?, self.lines.last()?);
        let across = (last.across().0, first.across().1);
        Some(area(&first.baseline, (self.from, self.to), across))
    }
}

/// How far apart two words of `lines`, and two ideographs, stand where nothing stretches
/// their line: as on `last`, the last of them where nothing fills that; or as the space
/// shown between the two has it; or as on the line that is stretched the least.
pub(super) fn by_itself(lines: &[&Edges], last: Option<&Edges>) -> (Option<f64>, Option<f64>) {
    let least = |between: fn(&Edges) -> Option<f64>| {
        let own = lines.iter().filter_map(|line| between(line));
        own.reduce(f64::min)
    };
    let shown = || middle(lines.iter().filter_map(|line| line.shown).collect());
    let space = last.and_then(|last| last.space).or_else(shown);
    let tracking = last.and_then(|last| last.tracking);
    (
        space.or_else(|| least(|line| line.space)),
        tracking.or_else(|| least(|line| line.tracking)),
    )
}

/// How `lines` are set, which read from right to left or not, `usual` what stands
/// between two words, and between two ideographs, where nothing stretches it; `ended`
/// says of one whether it ended though it had room for more.
pub(super) fn alignment(
    lines: &[&Edges],
    ended: &dyn Fn(usize) -> bool,
    rtl: bool,
    usual: (Option<f64>, Option<f64>),
) -> Alignment {
    let (start, end) = match rtl {
        true => (Alignment::Right, Alignment::Left),
        false => (Alignment::Left, Alignment::Right),
    };
    let ([_, after @ ..], [body @ .., _]) = (lines, lines) else {
        return start;
    };
    let read = |line: &&Edges| line.read(rtl);
    // Whether each of some lines is where it is to be, by how far off that it is.
    let flush = |lines: &[&Edges], off: &dyn Fn((f64, f64)) -> f64| {
        let near = |line: &&Edges| off(read(line)).abs() <= FLUSH_EMS * line.baseline.tall;
        lines.iter().all(near)
    };
    let (least, greatest) = lines.iter().map(read).reduce(both).unwrap_or_default();
    let begin = flush(lines, &|(from, _)| from - least);
    let finish = flush(lines, &|(_, to)| to - greatest);
    let centred = flush(lines, &|(from, to)| (from + to - least - greatest) / 2.0);

    // The first line may be indented, and the last may end anywhere, as one may that had
    // room for more.
    let (side, _) = after.iter().map(read).reduce(both).unwrap_or_default();
    let is_full = |line: &Edges| flush(&[line], &|(_, to)| to - greatest);
    let lines = body.iter().copied().enumerate();
    let (full, others): (Vec<_>, Vec<_>) = lines.partition(|(_, line)| is_full(line));
    let others = others.iter().filter(|(at, _)| !ended(*at)).count();
    // Lines that fill the box are made to, or happen to: two of them do not where they
    // have no spaces.
    let made = full
        .iter()
        .filter(|(_, line)| line.is_stretched(usual, KERNED_EMS));
    // It may take little to fill the box: two lines end at the very same place then, and
    // neither has its spaces as wide as the font has them.
    let even = full.iter().filter(|(_, line)| {
        let off = greatest - line.read(rtl).1;
        let own = (line.shown.or(usual.0), usual.1);
        off <= EVEN_EMS * line.baseline.tall
            && [usual, own]
                .iter()
                .all(|of| line.is_stretched(*of, EVEN_EMS))
    });
    let made = made.count().max(match even.count() {
        1 => 0,
        even => even,
    });
    let unspaced = full.iter().filter(|(_, line)| line.space.is_none()).count();
    let filled = flush(after, &|(from, _)| from - side)
        && match others {
            0 => made > 0 || unspaced >= 2,
            // One ended where the next word had no room any more looks like one nothing
            // fills: most of them are filled then.
            _ => made >= 2 && full.len() > others,
        };
    // Two lines, the first indented, may stand at the other side or in the middle
    // as well, and then they do.
    let other = body.len() == 1 && !begin && (finish || centred);
    if filled && !other {
        Alignment::Justify
    } else if begin {
        start
    } else if finish {
        end
    } else if centred {
        Alignment::Center
    } else {
        start
    }
}

/// From the lesser to the greater of two places along a line, of two pairs of them.
pub(super) fn both(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The middle one of `values`, the lesser of two.
pub(super) fn middle(mut values: Vec<f64>) -> Option<f64> {
    crate::sort::by(&mut values, f64::total_cmp);
    values.get(values.len().checked_sub(1)? / 2).copied()
}
