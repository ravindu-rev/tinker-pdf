//! How a paragraph is set: its box, its leading, its word spacing and its
//! alignment, read from where its lines stand (`docs/design/text-editing.md`,
//! "Its box, its leading and its alignment").

use tinker_pdf_content::text::FLUSH_EMS;

use super::stretch::{Baseline, Reading, Stretch, Unit};
use crate::{Alignment, Quad};

/// The step from a line to the next where there is one line alone, in ems.
const LEADING_EMS: f64 = 1.2;

/// How far the space between two words may be from that between two others, in
/// ems, and neither be stretched: a kern beside a space moves it by nearly as much.
const KERNED_EMS: f64 = 0.06;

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
}

impl Edges {
    /// Those of `line`, which reads as `reading`.
    fn of(line: &Stretch, reading: &Reading) -> Edges {
        // A glyph that says nothing is drawn all the same.
        let blank =
            |unit: &Unit| !unit.text.is_empty() && unit.text.chars().all(char::is_whitespace);
        let last = reading.units.iter().rposition(|unit| !blank(unit));
        let shown = last.and_then(|last| reading.units.get(..=last));
        let rooms = shown.unwrap_or_default().iter().map(|unit| line.room(unit));
        let (from, to) = rooms.reduce(both).unwrap_or_else(|| {
            let first = line.glyphs.first().map_or(0.0, |glyph| glyph.from);
            (first, first)
        });

        let mut units: Vec<&Unit> = reading.units.iter().collect();
        crate::sort::by_key(&mut units, |unit| (unit.glyphs.start, unit.glyphs.end));
        let spaces = units.windows(3).filter_map(|units| match units {
            [before, space, after] if !blank(before) && !blank(after) => {
                let one = matches!(&*space.text, " " | "\u{A0}");
                one.then(|| line.room(after).0 - line.room(before).1)
            }
            _ => None,
        });
        Edges {
            baseline: line.baseline,
            from,
            to,
            space: middle(spaces.collect()),
        }
    }

    /// Whether it shows anything but white space.
    fn shows(&self) -> bool {
        self.to > self.from
    }

    /// From where to where across it an em box goes, as extraction has one: of a
    /// column, half an em either side of it.
    fn across(&self) -> (f64, f64) {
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
    /// Between two words of a line nothing stretches.
    pub(super) space: Option<f64>,
    pub(super) alignment: Alignment,
    /// Whether it reads from right to left.
    pub(super) rtl: bool,
}

impl Frame {
    /// That of `lines`, each of which reads as the one of `readings` beside it;
    /// `None` of none.
    pub(super) fn of(lines: &[Stretch], readings: &[Reading]) -> Option<Frame> {
        let edges = lines
            .iter()
            .zip(readings)
            .map(|(line, reading)| Edges::of(line, reading));
        let lines: Vec<Edges> = edges.collect();
        let turned = readings.iter().filter(|reading| reading.is_right_to_left());
        let rtl = 2 * turned.count() > lines.len();
        let shown: Vec<&Edges> = lines.iter().filter(|line| line.shows()).collect();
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
        // box, or in the one that is stretched the least; and where none is, in the
        // usual one.
        let spaces: Vec<f64> = shown.iter().filter_map(|line| line.space).collect();
        let short = |line: &&&Edges| {
            let left = if rtl { line.from - from } else { to - line.to };
            left > FLUSH_EMS * line.baseline.tall
        };
        let own = shown.last().filter(short).and_then(|line| line.space);
        let least = own.or_else(|| spaces.iter().copied().reduce(f64::min));
        let alignment = alignment(&shown, rtl, least);
        let space = match alignment {
            Alignment::Justify => least,
            _ => middle(spaces),
        };
        Some(Frame {
            from,
            to,
            leading,
            space,
            alignment,
            rtl,
            lines,
        })
    }

    /// The box, from an em box over the first baseline to one under the last.
    pub(super) fn area(&self) -> Option<Quad> {
        let (first, last) = (self.lines.first()?, self.lines.last()?);
        let across = (last.across().0, first.across().1);
        Some(area(&first.baseline, (self.from, self.to), across))
    }
}

/// How `lines` are set, which read from right to left or not, `space` what stands
/// between two words where nothing stretches it.
fn alignment(lines: &[&Edges], rtl: bool, space: Option<f64>) -> Alignment {
    let (start, end) = match rtl {
        true => (Alignment::Right, Alignment::Left),
        false => (Alignment::Left, Alignment::Right),
    };
    let ([_, after @ ..], [body @ .., _]) = (lines, lines) else {
        return start;
    };
    // Where each is read from and to: what reads from the right is measured back.
    let read = |line: &&Edges| match rtl {
        true => (-line.to, -line.from),
        false => (line.from, line.to),
    };
    // Whether each of some lines is where it is to be, by how far off that it is.
    let flush = |lines: &[&Edges], off: &dyn Fn((f64, f64)) -> f64| {
        let near = |line: &&Edges| off(read(line)).abs() <= FLUSH_EMS * line.baseline.tall;
        lines.iter().all(near)
    };
    let (least, greatest) = lines.iter().map(read).reduce(both).unwrap_or_default();
    let begin = flush(lines, &|(from, _)| from - least);
    let finish = flush(lines, &|(_, to)| to - greatest);
    let centred = flush(lines, &|(from, to)| (from + to - least - greatest) / 2.0);

    // The first line may be indented, and the last may end anywhere.
    let (side, _) = after.iter().map(read).reduce(both).unwrap_or_default();
    let full = flush(body, &|(_, to)| to - greatest) && flush(after, &|(from, _)| from - side);
    // Lines that fill the box do so by their spaces, or happen to: two of them do
    // not where they have none.
    let stretched = |line: &&Edges| {
        let spaces = line.space.zip(space);
        spaces.is_some_and(|(own, space)| (own - space).abs() > KERNED_EMS * line.baseline.tall)
    };
    let unspaced = body.iter().filter(|line| line.space.is_none()).count();
    let filled = full && (body.iter().any(stretched) || unspaced >= 2);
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
fn both(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The middle one of `values`, the lesser of two.
fn middle(mut values: Vec<f64>) -> Option<f64> {
    crate::sort::by(&mut values, f64::total_cmp);
    values.get(values.len().checked_sub(1)? / 2).copied()
}
