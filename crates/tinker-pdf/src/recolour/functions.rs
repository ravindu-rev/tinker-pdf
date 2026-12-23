//! A function whose values are colours (7.10), as one whose values are those colours in
//! another device space.
//!
//! It is exact wherever a function can be. A conversion that is straight between two colours
//! is that of an exponential's ends; what a calculator can reckon is reckoned by one, the
//! function's own program, or one that does what it does, followed by what makes light of a
//! colour of its space and that light a colour of the other (8.6.4, 8.6.5). Everything else
//! is within half a level of 255 of what it is to be: an exponential by its ends still, where
//! that is; and what is of a profile, or a table, by samples, as many as that takes, among
//! which a table keeps its own unless it takes a great many more.

use std::cell::Cell;

use tinker_pdf_color::function::{parse_postscript, PsOp};
use tinker_pdf_color::{icc, ColorSpace, Function};

use super::colour::{inks, DeviceSpace};
use super::WhyLeft;

/// How far a colour that is sampled may be from what it is to be, in levels of 255, and how far
/// where it cannot be nearer.
pub(super) const TOLERANCE: f64 = 0.5;
pub(super) const A_LEVEL: f64 = 1.0;

/// How far one may be that is not, which is what is lost in the arithmetic.
const EXACT: f64 = 1e-6;

/// How deep the functions of a function are read, itself among them.
const MAX_DEPTH: u32 = 8;

/// Where between two samples a function is looked at: where a curve is about the furthest from
/// what goes evenly there, and at no round place, where one that goes up and down a whole number
/// of times would be at rest.
const LOOKS: [f64; 3] = [0.236_067_977_5, 0.458_980_337_5, 0.763_932_022_5];

/// Into how many steps a stretch is divided before it is halved instead.
const MOST_STEPS: usize = 256;

/// Over how many steps a calculator is looked at, by its input or by each of two, before a
/// table of fewer stands for it: it may do something else for a stretch between any two.
const STEPS_OF_ONE: [usize; 2] = [256, 64];

/// How much of what a function is asked for is no more seen: what changes within less of it
/// is a jump, of which one function has no more than so many.
const JUMP: f64 = 1.0 / 65_536.0;
const MOST_JUMPS: usize = 256;

/// The most samples that a function is given which has fewer.
const MOST_SAMPLES: usize = 1 << 19;

/// How many times as many places a table is given by one of its inputs at most: of several, and
/// of one alone, which may have more of them here than there.
const MOST_FINER: [usize; 2] = [1 << 10, 1 << 4];

/// How much may be reckoned for all the functions of a document: what evaluating each takes,
/// about, as often as it is.
const MOST_WORK: u64 = 1 << 28;

/// What is left of [`MOST_WORK`].
pub(super) struct Work(Cell<u64>);

impl Work {
    pub(super) fn new() -> Work {
        Work(Cell::new(MOST_WORK))
    }

    /// Counts `times` evaluations that take `each`.
    pub(super) fn takes(&self, times: usize, each: usize) -> Result<(), WhyLeft> {
        let taken = (times as u64).saturating_mul(each as u64);
        let left = self.0.get().checked_sub(taken).ok_or(WhyLeft::TooLarge)?;
        self.0.set(left);
        Ok(())
    }
}

/// From the space that colours are of to the one asked for.
#[derive(Clone, Copy)]
pub(super) struct Way<'s> {
    pub(super) from: &'s ColorSpace,
    pub(super) conversion: icc::Conversion,
    pub(super) to: DeviceSpace,
}

impl Way<'_> {
    /// What `components` are drawn in, or how light that is where the way is to grey.
    fn light(&self, components: &[f64]) -> [f64; 3] {
        let light = self.from.to_unrounded_light_in(components, self.conversion);
        match self.to {
            DeviceSpace::Gray => [weighed(light); 3],
            DeviceSpace::Rgb | DeviceSpace::Cmyk => light,
        }
    }

    /// `components` in the space asked for.
    pub(super) fn colour(&self, components: &[f64]) -> Vec<f64> {
        let light = self.light(components);
        match self.to {
            DeviceSpace::Gray => vec![light[0]],
            DeviceSpace::Rgb => light.to_vec(),
            DeviceSpace::Cmyk => inks(light).to_vec(),
        }
    }

    /// How far `made`, a colour of the space asked for, is from what `components` are, in
    /// levels of 255 of the channel it is furthest in.
    pub(super) fn apart(&self, components: &[f64], made: &[f64]) -> f64 {
        let wanted = self.light(components);
        let found = self
            .to
            .space()
            .to_light_in(made, icc::Conversion::default());
        let channels = wanted.into_iter().zip(found);
        channels.fold(0.0, |most: f64, (wanted, found)| {
            most.max((wanted - found).abs() * 255.0)
        })
    }

    /// The colours at the ends of what goes from `first` to `last`, and how far what is as far
    /// between them is at most from what is as far between those.
    fn ends(&self, first: &[f64], last: &[f64]) -> ([Vec<f64>; 2], f64) {
        let mut ends = [first, last].map(|end| self.colour(end));
        // Black is that with any ink beneath it, and the last of a ramp to it has the others'.
        if let ([Some(before), Some(after)], DeviceSpace::Cmyk) =
            (ends.each_ref().map(|end| end.last().copied()), self.to)
        {
            let [first, last] = &mut ends;
            if before >= 1.0 {
                first.clone_from(last);
                first[3] = 1.0;
            } else if after >= 1.0 {
                last.clone_from(first);
                last[3] = 1.0;
            }
        }
        let looks = (1..32).map(|at| f64::from(at) / 32.0);
        let far = looks.fold(0.0, |most: f64, far| {
            let is = between(first, last, far);
            most.max(self.apart(&is, &between(&ends[0], &ends[1], far)))
        });
        (ends, far)
    }

    /// `function` in the space asked for, over `inputs`, which each of its inputs lies
    /// between, and how far a value of it is off at most.
    pub(super) fn function(
        &self,
        function: &Function,
        inputs: &[(f64, f64)],
        work: &Work,
    ) -> Result<(Function, f64), WhyLeft> {
        if holds_none(function) || inputs.is_empty() {
            return Err(WhyLeft::Unread);
        }
        let mut off = 0.0;
        let made = self.made(function, inputs, work, &mut off)?;
        if depth(&made) <= MAX_DEPTH {
            return Ok((made, off));
        }
        off = 0.0;
        let made = self.sampled(function, inputs, work, &mut off)?;
        Ok((made, off))
    }

    fn made(
        &self,
        function: &Function,
        inputs: &[(f64, f64)],
        work: &Work,
        off: &mut f64,
    ) -> Result<Function, WhyLeft> {
        let mut straight = None;
        match (function, inputs) {
            (Function::Array(members), _) => {
                if let Some(joined) = joined(members) {
                    return self.made(&joined, inputs, work, off);
                }
            }
            (Function::Exponential { domain, .. }, [input]) => {
                straight = self.straight(function, within(*input, *domain));
                straight = straight.filter(|(_, far)| *far <= TOLERANCE);
            }
            (
                Function::Stitching {
                    domain,
                    functions,
                    bounds,
                    encode,
                },
                [_],
            ) if functions.len() == bounds.len() + 1 && encode.len() == functions.len() => {
                let piece = |(piece, encode): (&Function, &(f64, f64))| {
                    self.made(piece, &[*encode], work, off)
                };
                let pieces = functions.iter().zip(encode).map(piece);
                return Ok(Function::Stitching {
                    domain: *domain,
                    functions: pieces.collect::<Result<_, _>>()?,
                    bounds: bounds.clone(),
                    encode: encode.clone(),
                });
            }
            _ => {}
        }
        let is_exact = straight.as_ref().is_some_and(|(_, far)| *far <= EXACT);
        if !is_exact {
            if let Some(made) = self.reckoned(function, inputs, work)? {
                return Ok(made);
            }
        }
        match straight {
            Some((made, far)) => {
                if !is_exact {
                    *off = off.max(far);
                }
                Ok(made)
            }
            None => self.sampled(function, inputs, work, off),
        }
    }

    /// An exponential whose ends are those of `function`, one itself (7.10.3), and how far off
    /// what is between them is at most.
    fn straight(&self, function: &Function, input: (f64, f64)) -> Option<(Function, f64)> {
        let Function::Exponential { domain, c0, c1, n } = function else {
            return None;
        };
        let is_between = input.0 >= 0.0 && input.1 <= 1.0 && *n >= 0.0;
        let count = c0.len().max(c1.len());
        let ends = [(c0, 0.0), (c1, 1.0)].map(|(end, otherwise)| {
            let value = |at: usize| end.get(at).copied().unwrap_or(otherwise);
            (0..count).map(value).collect::<Vec<f64>>()
        });
        let ranges = self.from.ranges();
        let is_colour = |end: &Vec<f64>| {
            let mut values = end.iter().zip(&ranges);
            end.len() == ranges.len()
                && values.all(|(value, (low, high))| (*low..=*high).contains(value))
        };
        if !is_between || !ends.iter().all(is_colour) {
            return None;
        }
        let ([c0, c1], far) = self.ends(&ends[0], &ends[1]);
        let made = Function::Exponential {
            domain: *domain,
            c0,
            c1,
            n: *n,
        };
        Some((made, far))
    }

    /// A calculator that does what `function` does and takes the way after it (7.10.5), where
    /// it can reckon that.
    fn reckoned(
        &self,
        function: &Function,
        inputs: &[(f64, f64)],
        work: &Work,
    ) -> Result<Option<Function>, WhyLeft> {
        let ranges = self.from.ranges();
        if outputs(function) != ranges.len() {
            return Ok(None);
        }
        let mut program = Program::default();
        let is_done = program.does(function, inputs, &ranges);
        if is_done
            .and_then(|()| program.converts(self.from, self.to))
            .is_none()
        {
            return Ok(None);
        }
        let Ok(program) = parse_postscript(format!("{{ {}}}", program.0).as_bytes()) else {
            return Ok(None);
        };
        let made = Function::PostScript {
            domain: inputs.iter().map(|input| sorted(*input)).collect(),
            range: vec![(0.0, 1.0); self.to.components()],
            program,
        };
        // What is not as it says, short of values say, is sampled for what it comes to.
        let looks = looks(inputs);
        work.takes(looks.len(), weight(function) + weight(&made))?;
        let is_exact = looks.into_iter().all(|input| {
            let (is, made) = (function.eval(&input), made.eval(&input));
            self.apart(&is, &made) <= EXACT
        });
        Ok(is_exact.then_some(made))
    }

    /// A table of what `function` comes to, or several one after another (7.10.2, 7.10.4).
    fn sampled(
        &self,
        function: &Function,
        inputs: &[(f64, f64)],
        work: &Work,
        off: &mut f64,
    ) -> Result<Function, WhyLeft> {
        let [most, most_alone] = MOST_FINER;
        let own = Grid::of(function, inputs.len());
        let &[(first, last)] = inputs else {
            let grid = own.unwrap_or_else(|| Grid::even(inputs, 3));
            return self.closer(function, &grid, most, work, off);
        };
        if let Some(grid) = own {
            let made = self.closer(function, &grid, most_alone, work, off);
            if made != Err(WhyLeft::TooLarge) {
                return made;
            }
        }
        let (first, last) = sorted((first, last));
        let (mut pieces, whole) = (Pieces::default(), last - first);
        let mut from = first;
        for stop in stops(function, (first, last)) {
            // What there is at a bound is of what comes after it (7.10.4).
            self.along(function, (from, below(stop)), whole, work, off, &mut pieces)?;
            if let Some(piece) = pieces.all.last_mut() {
                piece.end = stop;
            }
            from = stop;
        }
        self.along(function, (from, last), whole, work, off, &mut pieces)?;
        let mut pieces = pieces.all;
        if let [piece] = &pieces[..] {
            if piece.encode == (first, last) {
                return pieces.pop().map(|one| one.function).ok_or(WhyLeft::Unread);
            }
        }
        let mut bounds: Vec<f64> = pieces.iter().map(|piece| piece.end).collect();
        bounds.pop();
        Ok(Function::Stitching {
            domain: (first, last),
            encode: pieces.iter().map(|piece| piece.encode).collect(),
            functions: pieces.into_iter().map(|piece| piece.function).collect(),
            bounds,
        })
    }

    /// The table of `function` at the places of `grid` and as many more between any two as it
    /// takes, which is by each input for itself, `most` times as many at most: with those, one
    /// that is within a level is near enough.
    fn closer(
        &self,
        function: &Function,
        grid: &Grid,
        most: usize,
        work: &Work,
        off: &mut f64,
    ) -> Result<Function, WhyLeft> {
        let mut finer = vec![1; grid.size.len()];
        let is_held = |samples| samples <= MOST_SAMPLES;
        // One of its own is as large as its data.
        if grid.samples.is_none() && !grid.samples(&finer).is_some_and(is_held) {
            return Err(WhyLeft::TooLarge);
        }
        let (furthest, table) = loop {
            let (table, far) = self.table(function, grid, &finer, work)?;
            let mut furthest = far.iter().copied().fold(0.0, f64::max);
            if furthest <= TOLERANCE && grid.samples.is_none() {
                furthest = furthest.max(self.all_over(function, &table, &grid.domain, work)?);
            }
            // Off between the inputs alone it is by all of them.
            let by_each = &far[..finer.len()];
            let is_between = by_each.iter().all(|far| *far <= TOLERANCE);
            let is_off = |far: f64| is_between || far > TOLERANCE;
            let mut axes = finer.iter().zip(by_each);
            let is_let = axes.all(|(finer, far)| !is_off(*far) || is_worth(*finer, most, *far));
            let closer = finer.iter().zip(by_each);
            let closer: Vec<usize> = closer
                .map(|(finer, far)| finer * if is_off(*far) { 2 } else { 1 })
                .collect();
            let is_last = !is_let || !grid.samples(&closer).is_some_and(is_held);
            if furthest <= TOLERANCE || is_last {
                break (furthest, table);
            }
            finer = closer;
        };
        if furthest > A_LEVEL {
            return Err(WhyLeft::TooLarge);
        }
        *off = off.max(furthest);
        Ok(table)
    }

    /// The tables of `function` from `first` to `last`, each by where it ends: even ones, and
    /// halves of what no such table is close to, until nothing is seen of what jumps.
    fn along(
        &self,
        function: &Function,
        (first, last): (f64, f64),
        whole: f64,
        work: &Work,
        off: &mut f64,
        pieces: &mut Pieces,
    ) -> Result<(), WhyLeft> {
        let middle = first + (last - first) / 2.0;
        let is_seen = last - first > whole * JUMP && first < middle && middle < last;
        let mut steps = 1;
        loop {
            let grid = Grid::even(&[(first, last)], steps + 1);
            let (table, far) = self.table(function, &grid, &[1], work)?;
            let mut far = far.into_iter().fold(0.0, f64::max);
            if far <= TOLERANCE {
                far = far.max(self.all_over(function, &table, &grid.domain, work)?);
            }
            let is_near = far <= TOLERANCE;
            if is_near || !is_seen {
                if is_near {
                    *off = off.max(far);
                }
                pieces.jumps += usize::from(!is_near);
                pieces.samples += steps + 1;
                pieces.all.push(match steps {
                    1 => self.even(function, (first, last)),
                    _ => Piece {
                        end: last,
                        function: table,
                        encode: (first, last),
                    },
                });
                let is_let = pieces.jumps <= MOST_JUMPS && pieces.samples <= MOST_SAMPLES;
                return is_let.then_some(()).ok_or(WhyLeft::TooLarge);
            }
            if !is_worth(steps, MOST_STEPS, far) {
                break;
            }
            steps *= 2;
        }
        self.along(function, (first, middle), whole, work, off, pieces)?;
        self.along(function, (middle, last), whole, work, off, pieces)
    }

    /// What goes evenly from what `function` is at `first` to what it is at `last` (7.10.3).
    fn even(&self, function: &Function, (first, last): (f64, f64)) -> Piece {
        let [c0, c1] = [first, last].map(|end| self.colour(&function.eval(&[end])));
        let function = Function::Exponential {
            domain: (0.0, 1.0),
            c0,
            c1,
            n: 1.0,
        };
        Piece {
            end: last,
            function,
            encode: (0.0, 1.0),
        }
    }

    /// How far off `table` is of `function` all over `inputs`, one or two, where that is a
    /// function that may be anything between the places it was held against.
    fn all_over(
        &self,
        function: &Function,
        table: &Function,
        inputs: &[(f64, f64)],
        work: &Work,
    ) -> Result<f64, WhyLeft> {
        let count = inputs.len();
        let steps = STEPS_OF_ONE.get(count.wrapping_sub(1));
        let steps = steps.map_or(1, |steps| grain(function, *steps));
        if steps <= 1 {
            return Ok(0.0);
        }
        let sizes = vec![steps; count];
        let looks = steps.saturating_pow(count as u32) * LOOKS.len();
        work.takes(looks, weight(function) + self.to.components())?;
        let looks = places(&sizes).flat_map(|place| LOOKS.map(|past| (place.clone(), past)));
        Ok(looks.fold(0.0, |most: f64, (place, past)| {
            let axes = place.iter().zip(inputs);
            let input = axes.map(|(at, (first, last))| {
                first + (last - first) * (*at as f64 + past) / steps as f64
            });
            let input: Vec<f64> = input.collect();
            most.max(self.apart(&function.eval(&input), &table.eval(&input)))
        }))
    }

    /// The table of `function` at the places of `grid` and as many times more by each input as
    /// `finer` has it; and how far off what lies between them is at most, by each input and,
    /// of several, between those.
    fn table(
        &self,
        function: &Function,
        grid: &Grid,
        finer: &[usize],
        work: &Work,
    ) -> Result<(Function, Vec<f64>), WhyLeft> {
        let sizes = grid.size.iter().zip(finer);
        let size: Vec<usize> = sizes.map(|(size, by)| (size - 1) * by + 1).collect();
        let count: usize = size.iter().product();
        let looks = if size.len() == 1 { 3 } else { size.len() + 1 };
        let each = weight(function) + self.to.components();
        work.takes(count.saturating_mul(looks + 1), each)?;
        // Where on the grid what is `past` a place of the table is.
        let on = |place: &[usize], past: &dyn Fn(usize) -> f64| -> Vec<f64> {
            let axes = place.iter().zip(finer).enumerate();
            axes.map(|(axis, (at, finer))| (*at as f64 + past(axis)) / *finer as f64)
                .collect()
        };
        let mut samples = Vec::with_capacity(count * self.to.components() * 2);
        for place in places(&size) {
            for value in self.colour(&grid.read(function, &on(&place, &|_| 0.0))) {
                let sample = (value.clamp(0.0, 1.0) * 65_535.0).round() as u16;
                samples.extend_from_slice(&sample.to_be_bytes());
            }
        }
        let ends = grid.encode.iter().zip(finer);
        let ends = ends.map(|((first, last), by)| (first * *by as f64, last * *by as f64));
        let table = Function::Sampled {
            domain: grid.domain.clone(),
            range: vec![(0.0, 1.0); self.to.components()],
            size: size.clone(),
            bits: 16,
            encode: ends.collect(),
            decode: Vec::new(),
            samples,
        };
        let mut far = vec![0.0; size.len() + 1];
        let mut look = |by: usize, place: Vec<f64>| {
            if let Some(input) = grid.input(&place) {
                let is = table.eval(&input);
                far[by] = self.apart(&function.eval(&input), &is).max(far[by]);
            }
        };
        let one = LOOKS.len() / 2;
        for place in places(&size) {
            let has_next = |axis: usize| place[axis] + 1 < size[axis];
            for axis in (0..size.len()).filter(|axis| has_next(*axis)) {
                // Of several inputs there are looks enough at one between any two places.
                let looks = if size.len() == 1 {
                    &LOOKS[..]
                } else {
                    &LOOKS[one..=one]
                };
                for past in looks {
                    look(axis, on(&place, &|at| if at == axis { *past } else { 0.0 }));
                }
            }
            if size.len() > 1 && (0..size.len()).all(has_next) {
                look(size.len(), on(&place, &|_| LOOKS[one]));
            }
        }
        Ok((table, far))
    }
}

/// Whether what is off by `far` levels with `steps` steps may be near with `most`: twice as many
/// are off by a quarter, on a curve.
fn is_worth(steps: usize, most: usize, far: f64) -> bool {
    let left = most as f64 / steps as f64;
    steps < most && far <= TOLERANCE * left * left
}

/// What stands for a function up to where it ends, and what that is asked for there.
struct Piece {
    end: f64,
    function: Function,
    encode: (f64, f64),
}

/// What stands for a function from one end of what it is asked for to the other.
#[derive(Default)]
struct Pieces {
    /// One after another.
    all: Vec<Piece>,
    /// How many samples those have, and how many of them are of a jump.
    samples: usize,
    jumps: usize,
}

/// How light a colour is that is drawn in this light (10.4.2.2).
fn weighed([red, green, blue]: [f64; 3]) -> f64 {
    0.3 * red + 0.59 * green + 0.11 * blue
}

/// What is `far` of the way from `first` to `last`.
pub(super) fn between(first: &[f64], last: &[f64], far: f64) -> Vec<f64> {
    let values = first.iter().zip(last);
    values
        .map(|(first, last)| first + far * (last - first))
        .collect()
}

fn sorted((first, last): (f64, f64)) -> (f64, f64) {
    (first.min(last), first.max(last))
}

/// What an input that lies between the numbers of `input` is held to by `domain`.
fn within(input: (f64, f64), domain: (f64, f64)) -> (f64, f64) {
    let ((first, last), (low, high)) = (sorted(input), sorted(domain));
    (first.clamp(low, high), last.clamp(low, high))
}

/// Whether `function` was not read, or has a part that was not.
fn holds_none(function: &Function) -> bool {
    match function {
        Function::Identity => true,
        Function::Stitching { functions, .. } | Function::Array(functions) => {
            functions.is_empty() || functions.iter().any(holds_none)
        }
        Function::Sampled { .. } | Function::Exponential { .. } | Function::PostScript { .. } => {
            false
        }
    }
}

/// Over how many steps `function` is to be looked at for nothing of it to be passed over: as
/// many as a table has, `of_a_calculator` of one, and none of a curve.
fn grain(function: &Function, of_a_calculator: usize) -> usize {
    match function {
        Function::PostScript { .. } => of_a_calculator,
        Function::Sampled { size, .. } => size.iter().copied().max().unwrap_or(1),
        Function::Stitching { functions, .. } | Function::Array(functions) => {
            let each = functions.iter().map(|one| grain(one, of_a_calculator));
            each.max().unwrap_or(1)
        }
        Function::Exponential { .. } | Function::Identity => 1,
    }
}

/// Where between `first` and `last` one function that `function` is made of ends and another
/// begins, in order.
fn stops(function: &Function, (first, last): (f64, f64)) -> Vec<f64> {
    let members = match function {
        Function::Array(members) => &members[..],
        _ => std::slice::from_ref(function),
    };
    let bounds = members.iter().flat_map(|member| match member {
        Function::Stitching { bounds, .. } => &bounds[..],
        _ => &[],
    });
    let is_between = |stop: &f64| first < *stop && *stop < last;
    let mut stops: Vec<f64> = bounds.copied().filter(is_between).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup();
    stops
}

/// The number right below `value`.
fn below(value: f64) -> f64 {
    match value {
        _ if value > 0.0 => f64::from_bits(value.to_bits() - 1),
        _ if value < 0.0 => f64::from_bits(value.to_bits() + 1),
        _ => -f64::from_bits(1),
    }
}

/// How deep the functions of `function` are, none in one that has none.
fn depth(function: &Function) -> u32 {
    match function {
        Function::Stitching { functions, .. } | Function::Array(functions) => {
            1 + functions.iter().map(depth).max().unwrap_or(0)
        }
        _ => 0,
    }
}

/// How many values `function` gives.
fn outputs(function: &Function) -> usize {
    match function {
        Function::Sampled { range, .. } | Function::PostScript { range, .. } => range.len(),
        Function::Exponential { c0, c1, .. } => c0.len().max(c1.len()),
        Function::Stitching { functions, .. } => functions.first().map_or(0, outputs),
        Function::Array(functions) => functions.iter().map(outputs).sum(),
        Function::Identity => 0,
    }
}

/// How much evaluating `function` takes, in what is read or done of it.
pub(super) fn weight(function: &Function) -> usize {
    fn steps(program: &[PsOp]) -> usize {
        let each = program.iter().map(|step| match step {
            PsOp::Block(block) => 1 + steps(block),
            _ => 1,
        });
        each.sum()
    }
    match function {
        Function::Sampled { range, size, .. } => {
            let corners = 1usize << size.len().min(8);
            range.len().saturating_mul(corners).min(1 << 13)
        }
        Function::Exponential { c0, c1, .. } => c0.len().max(c1.len()),
        Function::Stitching { functions, .. } => {
            functions.len() / 16 + functions.iter().map(weight).max().unwrap_or(0)
        }
        Function::Array(functions) => functions.iter().map(weight).sum(),
        Function::PostScript { program, .. } => steps(program),
        Function::Identity => 1,
    }
}

/// One function that gives the values of all of `members`, where they are of one kind and
/// differ in what they give alone (7.10.1).
fn joined(members: &[Function]) -> Option<Function> {
    let (first, others) = members.split_first()?;
    match first {
        Function::Exponential { domain, n, .. } => {
            let mut ends = [Vec::new(), Vec::new()];
            for member in members {
                let Function::Exponential {
                    domain: over,
                    c0,
                    c1,
                    n: power,
                } = member
                else {
                    return None;
                };
                if over != domain || power != n {
                    return None;
                }
                for at in 0..c0.len().max(c1.len()) {
                    ends[0].push(c0.get(at).copied().unwrap_or(0.0));
                    ends[1].push(c1.get(at).copied().unwrap_or(1.0));
                }
            }
            let [c0, c1] = ends;
            Some(Function::Exponential {
                domain: *domain,
                c0,
                c1,
                n: *n,
            })
        }
        Function::Stitching {
            domain,
            functions,
            bounds,
            encode,
        } => {
            let mut parts = vec![functions];
            for member in others {
                let Function::Stitching {
                    domain: over,
                    functions: parted,
                    bounds: at,
                    encode: by,
                } = member
                else {
                    return None;
                };
                let is_alike = (over, at, by) == (domain, bounds, encode);
                if !is_alike || parted.len() != functions.len() {
                    return None;
                }
                parts.push(parted);
            }
            let piece = |at: usize| {
                let of_each: Vec<Function> = parts.iter().map(|parts| parts[at].clone()).collect();
                joined(&of_each).unwrap_or(Function::Array(of_each))
            };
            Some(Function::Stitching {
                domain: *domain,
                functions: (0..functions.len()).map(piece).collect(),
                bounds: bounds.clone(),
                encode: encode.clone(),
            })
        }
        _ => None,
    }
}

/// Every place of a table of `sizes`, the first of which goes fastest (7.10.2).
fn places(sizes: &[usize]) -> impl Iterator<Item = Vec<usize>> + '_ {
    let count = sizes.iter().product();
    (0..count).map(move |mut at: usize| {
        let place = sizes.iter().map(|size| {
            let here = at % size;
            at /= size;
            here
        });
        place.collect()
    })
}

/// Inputs that lie between the numbers of each of `inputs`, by which two functions are told
/// apart: evenly spread over one or two, and of more every end and some between.
fn looks(inputs: &[(f64, f64)]) -> Vec<Vec<f64>> {
    let at = |far: &dyn Fn(usize) -> f64| -> Vec<f64> {
        let axes = inputs.iter().enumerate();
        axes.map(|(axis, (first, last))| first + (last - first) * far(axis))
            .collect()
    };
    let even = |steps: usize| {
        let sizes = vec![steps + 1; inputs.len()];
        let far = |place: Vec<usize>| at(&|axis| place[axis] as f64 / steps as f64);
        places(&sizes).map(far).collect()
    };
    match inputs.len() {
        1 => even(64),
        2 => even(8),
        count => {
            let alone = (0..count).flat_map(|one| {
                let ends = [(1.0, 0.0), (0.0, 1.0), (1.0, 0.5), (0.0, 0.5)];
                ends.map(|(here, there)| {
                    let far = move |axis| if axis == one { here } else { there };
                    at(&far)
                })
            });
            let scattered = (1..=32).map(|look: usize| {
                let far = move |axis: usize| {
                    let place = (look * 32 + axis) as u32;
                    let place = place.wrapping_mul(2_654_435_761) >> 24;
                    f64::from(place) / 255.0
                };
                at(&far)
            });
            let all = [0.0, 0.5, 1.0].map(|far| at(&move |_| far));
            alone.chain(scattered).chain(all).collect()
        }
    }
}

/// The places that a function is read at for a table of what it comes to.
struct Grid {
    domain: Vec<(f64, f64)>,
    /// How many places there are for each input.
    size: Vec<usize>,
    /// The places that the ends of the domain stand at.
    encode: Vec<(f64, f64)>,
    /// What there is at each place, where that is not what the function has for the input
    /// that stands there: a table, or several alike, whose samples it is, asked by them.
    samples: Option<Function>,
}

impl Grid {
    /// That of `function`, where it is a table of `inputs` or gives the values of several that
    /// have their samples at the same places.
    fn of(function: &Function, inputs: usize) -> Option<Grid> {
        let members = match function {
            Function::Array(members) => &members[..],
            _ => std::slice::from_ref(function),
        };
        let mut found: Option<Grid> = None;
        let mut asked = Vec::new();
        for member in members {
            let Function::Sampled {
                domain,
                range,
                size,
                bits,
                encode,
                decode,
                samples,
            } = member
            else {
                return None;
            };
            let is_whole = size.len() == inputs && domain.len() == inputs && !range.is_empty();
            if !is_whole || size.contains(&0) || !(1..=32).contains(bits) {
                return None;
            }
            // No more than the data holds, which is of zeros from there.
            let count = size
                .iter()
                .try_fold(1usize, |all, size| all.checked_mul(*size))?;
            let held = samples.len().saturating_mul(8) / (*bits as usize * range.len());
            if count > held.max(MOST_SAMPLES) {
                return None;
            }
            let places: Vec<(f64, f64)> =
                size.iter().map(|size| (0.0, (*size - 1) as f64)).collect();
            let at =
                |(axis, whole): (usize, &(f64, f64))| encode.get(axis).copied().unwrap_or(*whole);
            let grid = Grid {
                domain: domain.clone(),
                size: size.clone(),
                encode: places.iter().enumerate().map(at).collect(),
                samples: None,
            };
            let is_alike = found.as_ref().is_none_or(|found| {
                (&found.domain, &found.size, &found.encode)
                    == (&grid.domain, &grid.size, &grid.encode)
            });
            if !is_alike {
                return None;
            }
            found = Some(grid);
            asked.push(Function::Sampled {
                domain: places.clone(),
                range: range.clone(),
                size: size.clone(),
                bits: *bits,
                encode: places,
                decode: decode.clone(),
                samples: samples.clone(),
            });
        }
        let mut found = found?;
        found.samples = Some(Function::Array(asked));
        Some(found)
    }

    /// `count` places as far from each other all over what each of `inputs` lies between.
    fn even(inputs: &[(f64, f64)], count: usize) -> Grid {
        Grid {
            domain: inputs.iter().map(|input| sorted(*input)).collect(),
            encode: vec![(0.0, (count - 1) as f64); inputs.len()],
            size: vec![count; inputs.len()],
            samples: None,
        }
    }

    /// How many samples there are with as many times more places by each input as `finer` has
    /// it.
    fn samples(&self, finer: &[usize]) -> Option<usize> {
        let sizes = self.size.iter().zip(finer);
        let mut sizes = sizes.map(|(size, by)| (size - 1).checked_mul(*by)?.checked_add(1));
        sizes.try_fold(1usize, |all, size| all.checked_mul(size?))
    }

    /// What `function` is at `place`.
    fn read(&self, function: &Function, place: &[f64]) -> Vec<f64> {
        match &self.samples {
            Some(samples) => samples.eval(place),
            None => self
                .input(place)
                .map_or_else(Vec::new, |input| function.eval(&input)),
        }
    }

    /// The input that stands at `place`, where one does.
    fn input(&self, place: &[f64]) -> Option<Vec<f64>> {
        let axes = self.encode.iter().zip(&self.domain).zip(place);
        axes.map(|((encode, (first, last)), at)| {
            let (low, high) = sorted(*encode);
            if !(low..=high).contains(at) {
                return None;
            }
            let far = match encode.1 - encode.0 {
                0.0 => 0.0,
                whole => (at - encode.0) / whole,
            };
            Some(first + far * (last - first))
        })
        .collect()
    }
}

/// `program` as the stream of a calculator holds it (7.10.5).
pub(super) fn spelled(program: &[PsOp]) -> Vec<u8> {
    let mut steps = Program::default();
    steps.steps(program);
    format!("{{ {}}}", steps.0).into_bytes()
}

/// One of the functions of another, from where to where that asks it, and what it asks it for
/// there (7.10.4).
type Stitched<'f> = ((f64, f64), (&'f Function, &'f (f64, f64)));

/// The program of a calculator, without its braces: each step and a space.
#[derive(Default)]
struct Program(String);

impl Program {
    fn step(&mut self, steps: &str) {
        self.0.push_str(steps);
        self.0.push(' ');
    }

    fn number(&mut self, value: f64) {
        self.step(&format!("{value}"));
    }

    /// Has each of the values on top, one for each of `ranges`, lie within that.
    fn holds(&mut self, ranges: &[(f64, f64)]) {
        for (low, high) in ranges.iter().rev() {
            for (is_past, bound) in [("lt", low), ("gt", high)] {
                self.step(&format!("dup {bound} {is_past} {{ pop {bound} }} if"));
            }
            if ranges.len() > 1 {
                self.step(&format!("{} 1 roll", ranges.len()));
            }
        }
    }

    /// Has the inputs on top be the values of `function` at them, each within that of
    /// `ranges` that is its own. `None` where a calculator cannot do what it does.
    fn does(
        &mut self,
        function: &Function,
        inputs: &[(f64, f64)],
        ranges: &[(f64, f64)],
    ) -> Option<()> {
        match (function, inputs) {
            (
                Function::PostScript {
                    domain,
                    range,
                    program,
                },
                _,
            ) => {
                if domain.len() != inputs.len() || range.is_empty() {
                    return None;
                }
                let is_within = |(input, domain): (&(f64, f64), &(f64, f64))| {
                    sorted(*input) == within(*input, *domain)
                };
                if !inputs.iter().zip(domain).all(is_within) {
                    let domain: Vec<(f64, f64)> = domain.iter().map(|one| sorted(*one)).collect();
                    self.holds(&domain);
                }
                self.steps(program);
                let shades = range.iter().zip(ranges);
                let shades = shades.map(|(range, whole)| within(*range, *whole));
                self.holds(&shades.collect::<Vec<_>>());
            }
            (Function::Exponential { domain, c0, c1, n }, [input]) => {
                let held = within(*input, *domain);
                if held != sorted(*input) {
                    self.holds(&[sorted(*domain)]);
                }
                let is_whole = n.fract() == 0.0;
                if (held.0 < 0.0 && !is_whole) || (held.0 <= 0.0 && *n < 0.0) {
                    return None;
                }
                if *n != 1.0 {
                    self.number(*n);
                    self.step("exp");
                }
                let count = c0.len().max(c1.len());
                for at in 0..count {
                    let first = c0.get(at).copied().unwrap_or(0.0);
                    let last = c1.get(at).copied().unwrap_or(1.0);
                    let is_last = at + 1 == count;
                    if !is_last {
                        self.step("dup");
                    }
                    self.number(last - first);
                    self.step("mul");
                    self.number(first);
                    self.step("add");
                    if !is_last {
                        self.step("exch");
                    }
                }
                self.holds(ranges);
            }
            (
                Function::Stitching {
                    domain,
                    functions,
                    bounds,
                    encode,
                },
                [input],
            ) => {
                if functions.len() != bounds.len() + 1 || encode.len() != functions.len() {
                    return None;
                }
                if within(*input, *domain) != sorted(*input) {
                    self.holds(&[sorted(*domain)]);
                }
                let from = std::iter::once(domain.0).chain(bounds.iter().copied());
                let to = bounds.iter().copied().chain([domain.1]);
                let pieces = from.zip(to).zip(functions.iter().zip(encode));
                let pieces: Vec<Stitched<'_>> = pieces.collect();
                self.chooses(&pieces, bounds, ranges)?;
            }
            (Function::Array(members), _) => {
                let count = inputs.len();
                let (last, others) = members.split_last()?;
                let mut ranges = ranges;
                for member in others {
                    self.step(&match count {
                        1 => "dup".to_owned(),
                        _ => format!("{count} copy"),
                    });
                    let values = outputs(member);
                    let (its, rest) = ranges.split_at_checked(values)?;
                    self.does(member, inputs, its)?;
                    ranges = rest;
                    // Its values go under the inputs.
                    self.step(&format!("{} {values} roll", count + values));
                }
                self.does(last, inputs, ranges)?;
            }
            _ => return None,
        }
        Some(())
    }

    /// Has the input on top be the value of the one of `pieces` that it is in, where `bounds`
    /// are between them.
    fn chooses(
        &mut self,
        pieces: &[Stitched<'_>],
        bounds: &[f64],
        ranges: &[(f64, f64)],
    ) -> Option<()> {
        if let [((from, to), (function, encode))] = pieces {
            // As the input goes from one to the other, that of the piece does.
            let rise = (encode.1 - encode.0) / (to - from);
            if (from, to) != (&encode.0, &encode.1) {
                match rise.is_finite() {
                    true => {
                        self.number(*from);
                        self.step("sub");
                        self.number(rise);
                        self.step("mul");
                        self.number(encode.0);
                        self.step("add");
                    }
                    false => {
                        self.step("pop");
                        self.number(encode.0);
                    }
                }
            }
            return self.does(function, std::slice::from_ref(encode), ranges);
        }
        let half = pieces.len() / 2;
        let (before, after) = pieces.split_at_checked(half)?;
        let bound = bounds.get(half.checked_sub(1)?)?;
        self.step(&format!("dup {bound} lt {{"));
        self.chooses(before, bounds.get(..half - 1)?, ranges)?;
        self.step("} {");
        self.chooses(after, bounds.get(half..)?, ranges)?;
        self.step("} ifelse");
        Some(())
    }

    /// What the steps of `program` do.
    fn steps(&mut self, program: &[PsOp]) {
        for step in program {
            match step {
                PsOp::Number(value) => self.number(*value),
                PsOp::Op(name) => self.step(name),
                PsOp::Block(block) => {
                    self.step("{");
                    self.steps(block);
                    self.step("}");
                }
            }
        }
    }

    /// Has the colour on top, of `from` and within its ranges, be what it is in `to`. `None`
    /// where a calculator cannot reckon that.
    fn converts(&mut self, from: &ColorSpace, to: DeviceSpace) -> Option<()> {
        if (DeviceSpace::is(from), to) == (Some(DeviceSpace::Gray), DeviceSpace::Cmyk) {
            self.step("1 exch sub 0 0 0 4 -1 roll");
            return Some(());
        }
        self.steps(&from.light_steps()?);
        match to {
            DeviceSpace::Rgb => {}
            // As light as each of the three is, by how much of all light it is (10.4.2.2).
            DeviceSpace::Gray => self.step("0.11 mul exch 0.59 mul add exch 0.3 mul add"),
            // Black is what the lightest leaves, and each ink what its own light does of that.
            DeviceSpace::Cmyk => {
                self.step("3 copy");
                for _ in 0..2 {
                    self.step("2 copy lt { exch } if pop");
                }
                self.step("dup 0 eq { pop pop pop pop 0 0 0 1 } { 4 1 roll");
                for _ in 0..3 {
                    self.step("3 index div 1 exch sub 3 1 roll");
                }
                self.step("4 -1 roll 1 exch sub } ifelse");
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGETS: [DeviceSpace; 3] = [DeviceSpace::Gray, DeviceSpace::Rgb, DeviceSpace::Cmyk];

    fn calculator(inputs: usize, outputs: usize, program: &str) -> Function {
        Function::PostScript {
            domain: vec![(0.0, 1.0); inputs],
            range: vec![(0.0, 1.0); outputs],
            program: parse_postscript(program.as_bytes()).expect("a program"),
        }
    }

    fn ramp(c0: &[f64], c1: &[f64], n: f64) -> Function {
        Function::Exponential {
            domain: (0.0, 1.0),
            c0: c0.to_vec(),
            c1: c1.to_vec(),
            n,
        }
    }

    /// A table of bytes over `0..=1`, or over a square of it.
    fn table(size: &[usize], outputs: usize, samples: &[u8]) -> Function {
        Function::Sampled {
            domain: vec![(0.0, 1.0); size.len()],
            range: vec![(0.0, 1.0); outputs],
            size: size.to_vec(),
            bits: 8,
            encode: Vec::new(),
            decode: Vec::new(),
            samples: samples.to_vec(),
        }
    }

    fn stitch(functions: Vec<Function>, bounds: &[f64]) -> Function {
        Function::Stitching {
            domain: (0.0, 1.0),
            encode: vec![(0.0, 1.0); functions.len()],
            functions,
            bounds: bounds.to_vec(),
        }
    }

    /// Functions of one input that give colours of each device space.
    fn functions(space: DeviceSpace) -> Vec<(&'static str, Function)> {
        let count = space.components();
        let first = &[0.9, 0.1, 0.3, 0.2][..count];
        let last = &[0.2, 0.7, 0.3, 0.8][..count];
        let one = |at: usize, n: f64| ramp(&first[at..=at], &last[at..=at], n);
        let each = |one: &dyn Fn(usize) -> Function| Function::Array((0..count).map(one).collect());
        let pieces = |at: usize| stitch(vec![one(at, 1.0), one(at, 2.0)], &[0.4]);
        let body = "dup 0.3 gt { 1.4 mul } { 0.2 } ifelse 3 1 roll ".repeat(2);
        let program = format!("{{ dup dup dup {body} }}");
        vec![
            ("a ramp", ramp(first, last, 1.0)),
            ("a steep ramp", ramp(first, last, 2.5)),
            (
                "a ramp past what a colour is",
                ramp(&[-0.5; 4][..count], &[1.5; 4][..count], 1.0),
            ),
            ("a ramp to white", ramp(first, &[1.0; 4][..count], 1.0)),
            ("a ramp to nothing", ramp(first, &[0.0; 4][..count], 1.0)),
            (
                "ramps one after another",
                stitch(
                    vec![ramp(first, last, 1.0), ramp(last, first, 3.0)],
                    &[0.25],
                ),
            ),
            ("a ramp for each", each(&|at| one(at, 1.0))),
            (
                "a ramp of its own for each",
                each(&|at| one(at, 1.0 + at as f64)),
            ),
            ("ramps one after another for each", each(&pieces)),
            (
                "ramps with bounds of their own for each",
                each(&|at| {
                    let bounds = [0.2 + 0.2 * at as f64];
                    stitch(vec![one(at, 1.0), one(at, 2.0)], &bounds)
                }),
            ),
            ("a calculator", calculator(1, count, &program)),
        ]
    }

    fn within(input: f64) -> [(f64, f64); 1] {
        [(0.0, input)]
    }

    /// Holds `made` to being `function` in the space asked for wherever that is asked, by no
    /// more than `most` levels.
    #[track_caller]
    fn is_near(what: &str, way: &Way<'_>, (function, made): (&Function, &Function), most: f64) {
        for at in 0..=1_000 {
            let input = [f64::from(at) / 1_000.0];
            let (is, found) = (function.eval(&input), made.eval(&input));
            let far = way.apart(&is, &found);
            assert!(far <= most, "{what} to {:?} at {input:?}: {far}", way.to);
        }
    }

    /// **What one function can say is said exactly**, of every kind of it and between any two
    /// of the device spaces: by the ends of a ramp where the way between them is straight,
    /// which it is to grey from light always, and by what a calculator reckons where not.
    #[test]
    fn a_function_is_exact_between_device_spaces() {
        for from in TARGETS {
            let space = from.space();
            for (name, function) in functions(from) {
                for to in TARGETS.into_iter().filter(|to| *to != from) {
                    let way = Way {
                        from: &space,
                        conversion: icc::Conversion::default(),
                        to,
                    };
                    let what = format!("{name} of {from:?}");
                    let converted = way.function(&function, &within(1.0), &Work::new());
                    let (made, off) = converted.expect("it is converted");
                    assert_eq!(off, 0.0, "{what} to {to:?}");
                    is_near(&what, &way, (&function, &made), EXACT);
                    // The light of what is between two colours is what is between theirs.
                    let is_light = from != DeviceSpace::Cmyk;
                    let is_ramp = matches!(made, Function::Exponential { .. });
                    if matches!(name, "a ramp" | "a steep ramp" | "a ramp for each") {
                        let is_straight =
                            is_light && (from, to) != (DeviceSpace::Rgb, DeviceSpace::Cmyk);
                        assert_eq!(is_ramp, is_straight, "{what} to {to:?}: {made:?}");
                    }
                }
            }
        }
    }

    /// Where the light of what goes between two inks is what goes between their light, a ramp
    /// stays one: with as much black at both ends, or as much of the others, or with an end
    /// that is black.
    #[test]
    fn a_ramp_of_inks_is_one_where_it_is_straight() {
        let rgb = ColorSpace::DeviceRgb;
        let cmyk = ColorSpace::DeviceCmyk;
        let ramps: [(&ColorSpace, DeviceSpace, [&[f64]; 2], bool); 6] = [
            (
                &cmyk,
                DeviceSpace::Rgb,
                [&[0.1, 0.9, 0.0, 0.2], &[0.8, 0.0, 0.4, 0.2]],
                true,
            ),
            (
                &cmyk,
                DeviceSpace::Gray,
                [&[0.1, 0.9, 0.0, 0.2], &[0.1, 0.9, 0.0, 0.7]],
                true,
            ),
            (
                &cmyk,
                DeviceSpace::Rgb,
                [&[0.1, 0.9, 0.0, 0.2], &[0.8, 0.0, 0.4, 0.7]],
                false,
            ),
            (
                &rgb,
                DeviceSpace::Cmyk,
                [&[1.0, 0.0, 0.0], &[0.0, 1.0, 0.5]],
                true,
            ),
            (
                &rgb,
                DeviceSpace::Cmyk,
                [&[0.0, 0.0, 0.0], &[0.9, 0.3, 0.6]],
                true,
            ),
            (
                &rgb,
                DeviceSpace::Cmyk,
                [&[0.5, 0.2, 0.1], &[0.9, 0.3, 0.6]],
                false,
            ),
        ];
        for (from, to, [first, last], is_straight) in ramps {
            let way = Way {
                from,
                conversion: icc::Conversion::default(),
                to,
            };
            let function = ramp(first, last, 1.0);
            let (made, _) = way
                .function(&function, &within(1.0), &Work::new())
                .expect("it is converted");
            is_near("a ramp of inks", &way, (&function, &made), EXACT);
            let is_ramp = matches!(made, Function::Exponential { .. });
            assert_eq!(is_ramp, is_straight, "{first:?} to {last:?}");
        }
    }

    /// **A table stays one**, of the samples it has where what lies between two of them is what
    /// lies between what those come to, and of some between them where not.
    #[test]
    fn a_table_keeps_its_samples_among_its_own() {
        let rgb = ColorSpace::DeviceRgb;
        let samples = [
            10, 200, 30, 250, 128, 60, 40, 80, 90, 255, 255, 255, 90, 90, 200,
        ];
        let one = |at: usize| {
            let samples: Vec<u8> = samples.iter().skip(at).step_by(3).copied().collect();
            table(&[5], 1, &samples)
        };
        for function in [
            table(&[5], 3, &samples),
            Function::Array((0..3).map(one).collect()),
        ] {
            for (to, most) in [(DeviceSpace::Gray, 0.003), (DeviceSpace::Cmyk, 0.55)] {
                let way = Way {
                    from: &rgb,
                    conversion: icc::Conversion::default(),
                    to,
                };
                let (made, off) = way
                    .function(&function, &within(1.0), &Work::new())
                    .expect("it is converted");
                assert!(off <= most, "{to:?}: {off}");
                is_near("a table", &way, (&function, &made), most);
                let Function::Sampled { size, .. } = &made else {
                    panic!("{made:?}");
                };
                assert_eq!((size[0] - 1) % 4, 0, "{to:?}");
                assert_eq!(size[0] == 5, to == DeviceSpace::Gray, "{to:?}");
                for at in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let far = way.apart(&function.eval(&[at]), &made.eval(&[at]));
                    assert!(far < 0.003, "{to:?} at {at}: {far}");
                }
            }
        }
    }

    /// Where a table would take a great many more, down to black, it is several one after
    /// another, each as close as it takes.
    #[test]
    fn a_table_is_several_where_one_would_take_too_many() {
        let rgb = ColorSpace::DeviceRgb;
        let function = table(
            &[5],
            3,
            &[
                10, 200, 30, 250, 128, 0, 0, 0, 0, 255, 255, 255, 90, 90, 200,
            ],
        );
        let way = Way {
            from: &rgb,
            conversion: icc::Conversion::default(),
            to: DeviceSpace::Cmyk,
        };
        let converted = way.function(&function, &within(1.0), &Work::new());
        let (made, off) = converted.expect("it is converted");
        assert!(off <= TOLERANCE, "{off}");
        is_near(
            "a table to black",
            &way,
            (&function, &made),
            TOLERANCE + 0.05,
        );
        let Function::Stitching { functions, .. } = &made else {
            panic!("{made:?}");
        };
        assert!(functions.len() < 9, "{}", functions.len());
    }

    /// A function over a square: a calculator is one still, and a table has more samples both
    /// ways where it takes more.
    #[test]
    fn a_function_of_two_inputs_is_converted() {
        let square = [(0.0, 1.0), (0.0, 1.0)];
        let samples: Vec<u8> = (0..27u8).map(|at| at.wrapping_mul(83)).collect();
        let functions = [
            calculator(2, 3, "{ 2 copy mul 3 1 roll exch }"),
            table(&[3, 3], 3, &samples),
        ];
        for (function, most) in functions.into_iter().zip([EXACT, 0.6]) {
            for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
                let way = Way {
                    from: &ColorSpace::DeviceRgb,
                    conversion: icc::Conversion::default(),
                    to,
                };
                let converted = way.function(&function, &square, &Work::new());
                let (made, _) = converted.expect("it is converted");
                for at in 0..41 * 41 {
                    let input = [at % 41, at / 41].map(|at| f64::from(at) / 40.0);
                    let far = way.apart(&function.eval(&input), &made.eval(&input));
                    assert!(far <= most, "to {to:?} at {input:?}: {far}");
                }
            }
        }
    }

    /// Calibrated spaces of light and of grey, and one of L*a*b*.
    fn calibrated() -> [ColorSpace; 3] {
        let white = [0.9505, 1.0, 1.089];
        [
            ColorSpace::CalRgb {
                white,
                gamma: [2.2, 1.0, 1.8],
                matrix: [
                    0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
                ],
            },
            ColorSpace::CalGray { white, gamma: 1.4 },
            ColorSpace::Lab {
                range: [-100.0, 100.0, -100.0, 100.0],
            },
        ]
    }

    /// `space` by another that no calculator can reckon the colours of.
    fn through(space: &ColorSpace) -> ColorSpace {
        let count = space.components();
        ColorSpace::Separation {
            components: count,
            alternate: Box::new(space.clone()),
            tint: Box::new(calculator(count, count, "{ }")),
            colorants: tinker_pdf_color::Colorants::default(),
        }
    }

    /// **And it is from a calibrated space**, or one of L*a*b*, whose colours have other
    /// numbers than those from 0 to 1.
    #[test]
    fn a_function_is_exact_from_a_calibrated_space() {
        for space in calibrated() {
            let count = space.components();
            let ends = match &space {
                ColorSpace::Lab { .. } => [[20.0, 90.0, -140.0], [95.0, -80.0, 60.0]],
                _ => [[0.02, 0.9, 0.4], [0.6, 0.1, 1.2]],
            };
            let [first, last] = ends.each_ref().map(|end| &end[..count]);
            let one = |at: usize| ramp(&first[at..=at], &last[at..=at], 1.0 + at as f64);
            for (what, function) in [
                ("a ramp", ramp(first, last, 1.0)),
                (
                    "a ramp for each",
                    Function::Array((0..count).map(one).collect()),
                ),
                (
                    "ramps one after another",
                    stitch(
                        vec![ramp(first, last, 1.0), ramp(last, first, 3.0)],
                        &[0.25],
                    ),
                ),
            ] {
                for to in TARGETS {
                    let way = Way {
                        from: &space,
                        conversion: icc::Conversion::default(),
                        to,
                    };
                    let converted = way.function(&function, &within(1.0), &Work::new());
                    let (made, off) = converted.expect("it is converted");
                    assert_eq!(off, 0.0, "{what} to {to:?}");
                    is_near(what, &way, (&function, &made), EXACT);
                }
            }
        }
    }

    /// **What no calculator can reckon is sampled**, as closely as it takes and more closely
    /// where it jumps, so that nothing is seen of what is between there.
    #[test]
    fn what_no_function_can_say_is_sampled_closely() {
        let [light, ..] = calibrated();
        let light = through(&light);
        let jumps = "{ dup 0.3 gt { pop 1 0.2 0.1 } { dup 0.5 mul dup 0.1 } ifelse }";
        for (what, function, jump) in [
            ("a ramp", ramp(&[0.0, 0.9, 0.1], &[1.0, 0.0, 0.3], 1.0), 2.0),
            ("one that jumps", calculator(1, 3, jumps), 0.3),
        ] {
            for to in TARGETS {
                let way = Way {
                    from: &light,
                    conversion: icc::Conversion::default(),
                    to,
                };
                let (made, off) = way
                    .function(&function, &within(1.0), &Work::new())
                    .expect("it is converted");
                assert!(off <= TOLERANCE, "{what} to {to:?}: {off}");
                for at in 0..=1_000 {
                    let input = f64::from(at) / 1_000.0;
                    let (is, found) = (function.eval(&[input]), made.eval(&[input]));
                    let far = way.apart(&is, &found);
                    let is_at_a_jump = (input - jump).abs() < 1e-4;
                    assert!(
                        far <= TOLERANCE + 0.01 || is_at_a_jump,
                        "{what} to {to:?} at {input}: {far}"
                    );
                }
            }
        }
    }

    /// **Nothing of one is passed over** that is narrow: not a stretch that a calculator does
    /// something else for, and not one between two bounds of functions that are given one for
    /// each component, which begins to the bit where it did.
    #[test]
    fn what_is_narrow_is_converted_too() {
        let light = through(&ColorSpace::DeviceRgb);
        let narrow = |at: usize| {
            let bounds = [0.499, 0.501 + 0.1 * at as f64];
            let one = |first: f64, last: f64| ramp(&[first], &[last], 1.0);
            stitch(vec![one(0.1, 0.3), one(0.9, 0.8), one(0.2, 0.6)], &bounds)
        };
        for (what, function) in [
            (
                "a calculator",
                calculator(
                    1,
                    3,
                    "{ .4005 sub abs .003 lt { 1 .2 .1 } { .2 .2 .2 } ifelse }",
                ),
            ),
            ("bounds", Function::Array((0..3).map(narrow).collect())),
        ] {
            for to in TARGETS {
                let way = Way {
                    from: &light,
                    conversion: icc::Conversion::default(),
                    to,
                };
                let converted = way.function(&function, &within(1.0), &Work::new());
                let (made, off) = converted.expect("it is converted");
                assert!(off <= TOLERANCE, "{what} to {to:?}: {off}");
                is_near(what, &way, (&function, &made), TOLERANCE + 0.01);
            }
        }
    }

    /// A ramp of a space that leads to light goes by its ends where all between them is within
    /// half a level, and that is said.
    #[test]
    fn a_ramp_is_one_where_that_is_near() {
        let [_, grey, _] = calibrated();
        let near = ramp(&[0.6], &[0.62], 2.0);
        let far = ramp(&[0.0], &[1.0], 1.0);
        for (space, function, is_ramp, is_off) in [
            (&through(&ColorSpace::DeviceGray), &far, true, false),
            (&through(&grey), &near, true, true),
            (&through(&grey), &far, false, true),
        ] {
            let way = Way {
                from: space,
                conversion: icc::Conversion::default(),
                to: DeviceSpace::Rgb,
            };
            let converted = way.function(function, &within(1.0), &Work::new());
            let (made, off) = converted.expect("it is converted");
            assert_eq!(matches!(made, Function::Exponential { .. }), is_ramp);
            assert_eq!(off > 0.0, is_off, "{off}");
            is_near("a ramp", &way, (function, &made), off + 0.01);
        }
    }

    /// What takes more than may be reckoned is refused, and so is what was not read.
    #[test]
    fn what_is_not_to_be_converted_is_refused() {
        let [_, grey, _] = calibrated();
        let light = through(&grey);
        let way = |from| Way {
            from,
            conversion: icc::Conversion::default(),
            to: DeviceSpace::Rgb,
        };
        // One goes up and down some ten million times, and no table has the corner of the other.
        let noise = calculator(1, 1, "{ 3600000000 mul sin abs }");
        let corner = calculator(2, 1, "{ add .7 gt { 1 } { 0 } ifelse }");
        for (function, inputs) in [(noise, 1), (corner, 2)] {
            let refused = way(&light).function(&function, &vec![(0.0, 1.0); inputs], &Work::new());
            assert_eq!(refused.err(), Some(WhyLeft::TooLarge));
        }
        let grey = ColorSpace::DeviceGray;
        for unread in [
            Function::Identity,
            Function::Array(vec![Function::Identity]),
        ] {
            let refused = way(&grey).function(&unread, &within(1.0), &Work::new());
            assert_eq!(refused.err(), Some(WhyLeft::Unread));
        }
    }
}
