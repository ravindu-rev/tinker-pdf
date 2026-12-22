//! A formula's glyphs as the tree they were laid out from
//! (`docs/design/math-extraction.md`, "The tree").
//!
//! What stands on a row is an **atom**: a token, or what has been read as one
//! thing already. A smaller atom that stands raised or lowered beside a larger
//! one is its script, and a row of them hangs on the base it stands nearest
//! to. The smallest are hung first, so that a script holds its own scripts by
//! the time it is hung, and what hangs on nothing is the formula's own row.

use tinker_pdf_layout::math::letters::{self, Variant};
use tinker_pdf_layout::math::operators::{entry, Form};

use super::element::{self, MathElement, Nested, Pair};
use super::units::{Kind, Rect, Sheet, Style};
use super::zones::{tuck, Found, Overrun, Place, AFTER_BASE, BY_OPERAND, BY_OPERATOR, ON_BASELINE};
use super::{MAX_MATH_DEPTH, MAX_MATH_GLYPHS};

/// How much larger than the smallest of them a size may be and still be the
/// same.
const ONE_SIZE: f64 = 1.05;

/// How far apart two units of one script stand at most, in ems of their own.
const WITHIN_SCRIPT: f64 = 1.0;

/// How far from its base's baseline a script stands at least, in ems of the
/// base.
const SHIFTED: f64 = 0.08;

/// How much nearer to what follows it than to what it follows a script stands
/// that is before its base and not after one, in ems of the base, and how much
/// nearer to an operator than to an operand one that hangs on it.
const BEFORE: f64 = 0.3;
const ON_OPERATOR: f64 = 0.2;

/// What a base counts as standing further off for where the formula has a size
/// between it and the script, in ems: each script is a size smaller than what
/// it hangs on, and none is two.
const SKIPPED: f64 = 0.4;

/// What a script that laps its base counts as standing from it, as a share of
/// how far it does.
const LAP: f64 = 0.3;

/// What a script raised or lowered other than a face has it counts as standing
/// from its base, as a share of how far it is off by more than [`SLACK`] ems.
const STRAIN: f64 = 0.5;
const SLACK: f64 = 0.1;

/// The widest space between two words or numbers of one text that stand
/// against each other, in ems.
const TOUCHING: f64 = 0.12;

/// How far over or under a delimiter what it encloses reaches where the
/// delimiter says that it did not grow, in ems.
const OUTGROWN: f64 = 0.15;

/// What reading a formula came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Reading {
    /// The elements side by side in its `math` element; `None` where it holds
    /// what is not read.
    pub(super) row: Option<Vec<MathElement>>,
    /// Whether some of it nests too deep to be read as more than its tokens.
    pub(super) deep: bool,
}

/// Reads the formula `found` on `sheet`.
pub(super) fn read(sheet: &Sheet, found: &Found) -> Result<Reading, Overrun> {
    let atoms: Vec<Atom> = found
        .units
        .iter()
        .zip(&found.places)
        .map(|(unit, place)| Atom {
            place: *place,
            ink: sheet.units[*unit].ink,
            unit: *unit,
        })
        .collect();
    // What stands about a bar, or over or under something, is not on one row.
    if !found.bars.is_empty() || found.stacked || atoms.iter().any(|atom| atom.place.radical) {
        return Ok(Reading::default());
    }
    let whole: Vec<usize> = (0..atoms.len()).collect();
    let mut reader = Reader {
        sheet,
        atoms,
        sizes: Vec::new(),
        budget: MAX_MATH_GLYPHS * MAX_MATH_GLYPHS,
        deep: false,
    };
    let mut lines = reader.settle(&whole)?;
    let line = lines.pop().filter(|_| lines.is_empty());
    let row = line.map(|line| {
        let row = reader.row(line);
        row.into_iter().map(|built| built.nested.element).collect()
    });
    Ok(Reading {
        row,
        deep: reader.deep,
    })
}

/// What stands on a row.
#[derive(Clone, Debug)]
struct Atom {
    place: Place,
    /// The box of all it draws.
    ink: Rect,
    /// The token it is, by its place among the sheet's units.
    unit: usize,
}

/// Where a script stands: before its base or after it, over its baseline or
/// under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Side {
    before: bool,
    raised: bool,
}

/// An atom with what hangs on it.
#[derive(Clone, Debug)]
struct Hung {
    atom: usize,
    scripts: Vec<Script>,
    /// Where all of it starts and ends, and its foot and its top.
    from: f64,
    to: f64,
    span: (f64, f64),
    /// How many rows it is, each a script of the last.
    levels: usize,
}

/// A row that hangs on a base.
#[derive(Clone, Debug)]
struct Script {
    side: Side,
    from: f64,
    to: f64,
    baseline: f64,
    row: Vec<Hung>,
}

/// The foot and the top of two things together.
fn spanning(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// Atoms of one size side by side on one line, by their places among those
/// being read.
#[derive(Clone, Debug)]
struct Chain {
    members: Vec<usize>,
    from: f64,
    to: f64,
    size: f64,
    /// The baseline they stand on, or would for their axis.
    baseline: f64,
    /// The foot and the top of all of them, with what hangs on them.
    span: (f64, f64),
}

/// An element with what the ones round it have to know of it.
#[derive(Clone, Debug, Default)]
struct Built {
    nested: Nested,
    ink: Option<Rect>,
}

impl Built {
    fn ink(&self) -> Rect {
        self.ink.unwrap_or(Rect::EMPTY)
    }
}

/// A delimiter of a row that nothing has closed yet.
struct Opened<'a> {
    /// Where it stands among the row's elements.
    at: usize,
    kind: Kind,
    text: &'a str,
    /// What hangs before it, which is before all that it opens.
    scripts: Vec<Script>,
    ink: Rect,
    size: f64,
}

struct Reader<'a> {
    sheet: &'a Sheet,
    atoms: Vec<Atom>,
    /// The sizes of the atoms being read, the smallest first, those that are
    /// one size once.
    sizes: Vec<f64>,
    /// How many more comparisons the formula may ask for.
    budget: usize,
    deep: bool,
}

impl<'a> Reader<'a> {
    fn spend(&mut self, work: usize) -> Result<(), Overrun> {
        self.budget = self.budget.checked_sub(work).ok_or(Overrun)?;
        Ok(())
    }

    /// Hangs the smaller of the atoms `ids` on the larger they belong to and
    /// hands back the lines that are left, from the top.
    fn settle(&mut self, ids: &[usize]) -> Result<Vec<Vec<Hung>>, Overrun> {
        let mut live: Vec<Option<Hung>> = ids
            .iter()
            .map(|at| {
                let Atom { place, ink, .. } = &self.atoms[*at];
                Some(Hung {
                    atom: *at,
                    scripts: Vec::new(),
                    from: place.from,
                    to: place.to,
                    span: (ink.y0, ink.y1),
                    levels: 1,
                })
            })
            .collect();
        let sizes: Vec<f64> = ids.iter().map(|at| self.atoms[*at].place.sizes.0).collect();
        let mut order: Vec<usize> = (0..ids.len()).collect();
        crate::sort::by(&mut order, |a, b| sizes[*a].total_cmp(&sizes[*b]));
        self.sizes = order.iter().map(|at| sizes[*at]).collect();
        self.sizes.dedup_by(|next, one| *next <= ONE_SIZE * *one);
        let mut rest = &order[..];
        while let Some(first) = rest.first() {
            let class = rest.partition_point(|at| sizes[*at] <= ONE_SIZE * sizes[*first]);
            let (own, larger) = rest.split_at(class);
            rest = larger;
            if larger.is_empty() {
                break;
            }
            // One that is too far off by itself may be level with one that hangs
            // on the same base by then.
            let chains = self.chains(own, larger, &live)?;
            let left = self.hang(chains, &mut live)?;
            self.hang(left, &mut live)?;
        }
        let left: Vec<usize> = (0..live.len()).filter(|at| live[*at].is_some()).collect();
        let mut lines: Vec<(f64, Vec<Hung>)> = self
            .chains(&left, &[], &live)?
            .into_iter()
            .map(|chain| {
                let line = chain.members.iter().filter_map(|at| live[*at].take());
                (chain.baseline, line.collect())
            })
            .collect();
        crate::sort::by(&mut lines, |a, b| b.0.total_cmp(&a.0));
        Ok(lines.into_iter().map(|(_, line)| line).collect())
    }

    /// Hangs each of `chains` on what it belongs to and hands back those that
    /// belong to nothing.
    fn hang(
        &mut self,
        chains: Vec<Chain>,
        live: &mut [Option<Hung>],
    ) -> Result<Vec<Chain>, Overrun> {
        let mut left = Vec::new();
        for chain in chains {
            let Some((base, side)) = self.base(&chain, live)? else {
                left.push(chain);
                continue;
            };
            let members = chain.members.iter();
            let row = members.filter_map(|at| live[*at].take()).collect();
            let row = self.within(row);
            if let Some(base) = &mut live[base] {
                base.from = base.from.min(chain.from);
                base.to = base.to.max(chain.to);
                base.span = spanning(base.span, chain.span);
                let levels = row.iter().map(|hung| hung.levels + 1);
                base.levels = levels.fold(base.levels, usize::max);
                base.scripts.push(Script {
                    side,
                    from: chain.from,
                    to: chain.to,
                    baseline: chain.baseline,
                    row,
                });
            }
        }
        Ok(left)
    }

    /// A row that is about to hang on another: itself, or, where scripts of
    /// scripts go on deeper than is read, all of it on one row.
    fn within(&mut self, row: Vec<Hung>) -> Vec<Hung> {
        if row.iter().all(|hung| hung.levels < MAX_MATH_DEPTH) {
            return row;
        }
        self.deep = true;
        let mut flat = Vec::new();
        let mut left = row;
        while let Some(mut hung) = left.pop() {
            left.extend(hung.scripts.drain(..).flat_map(|script| script.row));
            hung.levels = 1;
            flat.push(hung);
        }
        crate::sort::by(&mut flat, |a, b| a.from.total_cmp(&b.from));
        flat
    }

    /// The atoms `own` as the lines they stand on, each from its start. Where
    /// `larger` ones stand about, those of one line are no further apart than
    /// one script's are, with nothing between them that tells them apart.
    fn chains(
        &mut self,
        own: &[usize],
        larger: &[usize],
        live: &[Option<Hung>],
    ) -> Result<Vec<Chain>, Overrun> {
        let mut order: Vec<(usize, &Hung)> = own
            .iter()
            .filter_map(|at| Some((*at, live[*at].as_ref()?)))
            .collect();
        crate::sort::by(&mut order, |a, b| a.1.from.total_cmp(&b.1.from));
        let mut chains: Vec<Chain> = Vec::new();
        for (at, hung) in order {
            self.spend(chains.len() + 1)?;
            let next = self.alone(at, hung);
            let place = &self.atoms[hung.atom].place;
            let gap_after = |chain: &Chain| {
                let last = live[*chain.members.last()?].as_ref()?;
                let gap = next.from - chain.to;
                (self.atoms[last.atom].place.is_on_row(place)
                    && (larger.is_empty() || gap <= WITHIN_SCRIPT * next.size))
                    .then_some(gap)
            };
            let nearest = chains
                .iter()
                .enumerate()
                .filter_map(|(at, chain)| Some((at, gap_after(chain)?)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let parted = match nearest {
                Some((chain, gap)) if gap > BY_OPERAND * next.size && !larger.is_empty() => {
                    self.spend(own.len() + larger.len())?;
                    self.is_parted(&chains[chain], &next, own, larger, live)
                }
                _ => false,
            };
            match nearest.filter(|_| !parted) {
                Some((chain, _)) => {
                    let chain = &mut chains[chain];
                    chain.members.push(at);
                    chain.to = chain.to.max(next.to);
                    chain.span = spanning(chain.span, next.span);
                }
                None => chains.push(next),
            }
        }
        Ok(chains)
    }

    /// `hung`, which stands at `at`, as a line of its own.
    fn alone(&self, at: usize, hung: &Hung) -> Chain {
        let place = &self.atoms[hung.atom].place;
        let size = place.sizes.0;
        Chain {
            members: vec![at],
            from: hung.from,
            to: hung.to,
            size,
            baseline: place.line(self.sheet.axis),
            span: hung.span,
        }
    }

    /// Whether `next`, on the line of `chain` after a space, is of another row
    /// for what stands between the two: a larger atom it is a script of, or,
    /// where no operator explains the space, one of their own size that ends
    /// there on the other side of the base, as an index between two others does
    /// and the longer one of a pair.
    fn is_parted(
        &self,
        chain: &Chain,
        next: &Chain,
        own: &[usize],
        larger: &[usize],
        live: &[Option<Hung>],
    ) -> bool {
        let size = next.size;
        let kind = |chain: &Chain| {
            let last = chain.members.last().and_then(|at| live[*at].as_ref());
            last.map(|last| self.atoms[last.atom].place.kind)
        };
        let ends = |kind: Kind| kind.is_operand() || matches!(kind, Kind::Close | Kind::Either);
        let starts = |kind: Kind| kind.is_operand() || matches!(kind, Kind::Open | Kind::Either);
        let operands = kind(chain).is_some_and(ends) && kind(next).is_some_and(starts);
        let spaced = !operands && next.from - chain.to <= BY_OPERATOR * size;
        let (from, to) = (chain.to - LAP * size, next.from + LAP * size);
        let hung = |at: &usize| live[*at].as_ref();
        let between = |other: &&Hung| other.from >= from && other.to <= to;
        let ends = |other: &&Hung| other.to > chain.to && other.to <= to;
        larger.iter().filter_map(hung).filter(between).any(|other| {
            let stands = |row: &Chain, before: bool| {
                let side = self.beside(row, other);
                side.is_some_and(|(side, _)| side.before == before)
            };
            // The two sides of a base are lowered together.
            stands(next, false)
                && (self.reaches(next, other)
                    || (stands(chain, true) && self.reaches(chain, other)))
        }) || (!spaced
            && own.iter().filter_map(hung).filter(ends).any(|other| {
                let place = &self.atoms[other.atom].place;
                let line = place.baseline.unwrap_or(place.axis);
                (0.15 * size..=1.6 * size).contains(&(line - chain.baseline).abs())
            }))
    }

    /// What the row `chain` hangs on, by its place in `live`, and on which side
    /// of it.
    fn base(
        &mut self,
        chain: &Chain,
        live: &[Option<Hung>],
    ) -> Result<Option<(usize, Side)>, Overrun> {
        self.spend(live.len())?;
        let hangs = live.iter().enumerate().filter_map(|(at, base)| {
            let (side, cost) = self.hangs(chain, base.as_ref()?)?;
            Some((at, side, cost))
        });
        let nearest = hangs.min_by(|a, b| a.2.total_cmp(&b.2));
        Ok(nearest.map(|(at, side, _)| (at, side)))
    }

    /// The side of `base` that `chain` hangs on, if it does, and how far from
    /// it that is, in ems.
    fn hangs(&self, chain: &Chain, base: &Hung) -> Option<(Side, f64)> {
        let (side, cost) = self.beside(chain, base)?;
        // What stands on the two sides of a base is raised or lowered together,
        // as far as the taller of them asks for.
        let level =
            |script: &Script| (script.baseline - chain.baseline).abs() <= ON_BASELINE * chain.size;
        if base.scripts.iter().any(level) {
            return Some((side, cost));
        }
        self.reaches(chain, base)
            .then(|| (side, cost + self.strained(chain, base)))
    }

    /// Whether `chain` is raised or lowered no further than `base` reaches: what
    /// hangs on it puts it further off.
    fn reaches(&self, chain: &Chain, base: &Hung) -> bool {
        let (foot, top) = self.atoms[base.atom].place.height(self.sheet.axis);
        chain.baseline.min(chain.span.0) <= top
            && (chain.baseline + 0.45 * chain.size).max(chain.span.1) >= foot
    }

    /// The side of `base` that `chain` stands beside, raised or lowered as its
    /// script is, and how far from it that is, in ems.
    fn beside(&self, chain: &Chain, base: &Hung) -> Option<(Side, f64)> {
        let atom = &self.atoms[base.atom];
        let place = &atom.place;
        let em = place.em();
        if !place.takes(chain.size) {
            return None;
        }
        let shift = chain.baseline - place.line(self.sheet.axis);
        if shift.abs() < SHIFTED * em {
            return None;
        }
        // From the base alone, or from it with what hangs on it already and as
        // far as its letter leans.
        let beyond = |at: f64, near: f64, far: f64| {
            if at < near {
                at - near
            } else {
                (at - far.max(near)).max(0.0)
            }
        };
        let after = beyond(chain.from, place.to, base.to.max(atom.ink.x1));
        let before = beyond(-chain.to, -place.from, -base.from);
        let operand = place.kind.is_operand() || place.kind == Kind::Prose || place.kind.is_fence();
        let widest = if operand { BY_OPERAND } else { BY_OPERATOR };
        let is_after = !matches!(place.kind, Kind::Open | Kind::Punct)
            && (-tuck(place) * em..=AFTER_BASE * em).contains(&after);
        let is_before = place.kind != Kind::Close && (-0.25 * em..=widest * em).contains(&before);
        let size = place.sizes.0;
        let cost = |gap: f64| {
            if gap < 0.0 {
                -LAP * gap / size
            } else {
                gap / size
            }
        };
        let penalty = if operand { 0.0 } else { ON_OPERATOR }
            + if self.skips(chain.size, size) {
                SKIPPED
            } else {
                0.0
            };
        let (after, before) = (penalty + cost(after), BEFORE + cost(before));
        let side = |before| Side {
            before,
            raised: shift > 0.0,
        };
        if is_after && !(is_before && before < after) {
            Some((side(false), after))
        } else {
            is_before.then_some((side(true), before))
        }
    }

    /// Whether one of the sizes being read is between the two.
    fn skips(&self, small: f64, large: f64) -> bool {
        let next = self.sizes.partition_point(|size| *size <= ONE_SIZE * small);
        self.sizes
            .get(next)
            .is_some_and(|size| ONE_SIZE * size < large)
    }

    /// How much further than a face raises or lowers a script `chain` is from
    /// the row of `base`, in ems: a superscript a little under half an em, or as
    /// its base or its own subscript has it, and a subscript a fifth.
    fn strained(&self, chain: &Chain, base: &Hung) -> f64 {
        let atom = &self.atoms[base.atom];
        let size = atom.place.sizes.0;
        let Some(line) = atom.place.baseline.filter(|_| !atom.place.grows) else {
            return 0.0;
        };
        let shift = chain.baseline - line;
        let (foot, top) = (chain.baseline - chain.span.0, chain.span.1 - chain.baseline);
        let usual = if shift > 0.0 {
            (0.42 * size)
                .max(atom.ink.y1 - line - 0.3 * size)
                .max(foot + 0.15 * size)
        } else {
            (0.2 * size)
                .max(line - atom.ink.y0 + 0.1 * size)
                .max(top - 0.35 * size)
        };
        STRAIN * ((shift.abs() - usual).abs() / size - SLACK).max(0.0)
    }

    /// The elements side by side on a row, each delimiter with its partner and
    /// what stands between them as one.
    fn row(&mut self, row: Vec<Hung>) -> Vec<Built> {
        let ahead = self.bars_ahead(&row);
        let mut out: Vec<Built> = Vec::new();
        let mut open: Vec<Opened<'a>> = Vec::new();
        // Whether what stands last ends an operand, and, where it is text,
        // where that ends.
        let mut operand = false;
        let mut text: Option<f64> = None;
        for (hung, ahead) in row.into_iter().zip(ahead) {
            let text_to = text.take();
            let at = self.atoms[hung.atom].unit;
            let sheet = self.sheet;
            let unit = &sheet.units[at];
            let token = self.token(at);
            if matches!(unit.kind, Kind::Word | Kind::Prose) && hung.scripts.is_empty() {
                match (text_to, out.last_mut()) {
                    (Some(to), Some(last)) => {
                        let text = &mut last.nested.element.text;
                        if unit.from - to > TOUCHING * unit.size {
                            text.push(' ');
                        }
                        text.push_str(&unit.text);
                        last.ink = Some(last.ink().union(unit.ink));
                    }
                    _ => out.push(token),
                }
                (operand, text) = (true, Some(unit.to));
                continue;
            }
            let partner = match unit.kind {
                Kind::Close => open.iter().rposition(|other| other.kind == Kind::Open),
                Kind::Either if operand => open
                    .len()
                    .checked_sub(1)
                    .filter(|last| open[*last].text == unit.text),
                _ => None,
            };
            if let Some(partner) = partner {
                for unclosed in open.split_off(partner + 1) {
                    self.hang_on_token(&mut out, unclosed);
                }
                if let Some(opened) = open.pop() {
                    let group = self.group(&mut out, &opened, token, unit.size);
                    let mut scripts = opened.scripts;
                    scripts.extend(hung.scripts);
                    let group = self.scripted(group, scripts);
                    out.push(group);
                }
                operand = true;
            } else if unit.kind == Kind::Open || (unit.kind == Kind::Either && (!operand || ahead))
            {
                open.push(Opened {
                    at: out.len(),
                    kind: unit.kind,
                    text: &unit.text,
                    scripts: hung.scripts,
                    ink: unit.ink,
                    size: unit.size,
                });
                out.push(token);
                operand = false;
            } else {
                let token = self.scripted(token, hung.scripts);
                out.push(token);
                // A factorial ends the operand it is of.
                let after = operand && entry(&unit.text, Form::Postfix).is_some();
                operand = after
                    || unit.kind.is_operand()
                    || matches!(unit.kind, Kind::Prose | Kind::Close);
            }
        }
        for unclosed in open {
            self.hang_on_token(&mut out, unclosed);
        }
        out
    }

    /// For each unit of `row`, whether it is a bar that opens though it stands
    /// after an operand, as the third of `|a||b|` does: an odd number of the
    /// same follow it at its depth, and it stands against what follows it.
    fn bars_ahead(&self, row: &[Hung]) -> Vec<bool> {
        // How many of each have been seen at each depth, from the end.
        let mut seen: Vec<Vec<(&str, usize)>> = vec![Vec::new()];
        let mut ahead = vec![false; row.len()];
        let mut next = f64::INFINITY;
        for (at, hung) in row.iter().enumerate().rev() {
            let unit = &self.sheet.units[self.atoms[hung.atom].unit];
            match unit.kind {
                Kind::Close => seen.push(Vec::new()),
                Kind::Open if seen.len() > 1 => {
                    seen.pop();
                }
                Kind::Either => {
                    if let Some(level) = seen.last_mut() {
                        match level.iter_mut().find(|(text, _)| *text == unit.text) {
                            Some((_, count)) => {
                                ahead[at] =
                                    *count % 2 == 1 && next - unit.to < TOUCHING * unit.size;
                                *count += 1;
                            }
                            None => level.push((&unit.text, 1)),
                        }
                    }
                }
                _ => {}
            }
            next = hung.from;
        }
        ahead
    }

    /// Puts what hangs before a delimiter that nothing closed on it alone.
    fn hang_on_token(&mut self, out: &mut [Built], opened: Opened<'a>) {
        if opened.scripts.is_empty() {
            return;
        }
        if let Some(slot) = out.get_mut(opened.at) {
            let token = std::mem::take(slot);
            *slot = self.scripted(token, opened.scripts);
        }
    }

    /// What `opened` and `close` enclose, with them, taken off the end of
    /// `out`.
    fn group(
        &mut self,
        out: &mut Vec<Built>,
        opened: &Opened<'a>,
        close: Built,
        size: f64,
    ) -> Built {
        let mut whole = out.split_off(opened.at);
        let content = whole
            .iter()
            .skip(1)
            .fold(Rect::EMPTY, |ink, built| ink.union(built.ink()));
        let slack = OUTGROWN * size.max(opened.size);
        let outgrown = |fence: Rect| content.y1 > fence.y1 + slack || content.y0 < fence.y0 - slack;
        let grew = !(outgrown(opened.ink) && outgrown(close.ink()));
        whole.push(close);
        let last = whole.len() - 1;
        for at in [0, last] {
            if !grew {
                let fence = std::mem::take(&mut whole[at].nested.element);
                whole[at].nested.element = fence.with("stretchy", "false");
            }
        }
        self.holding("mrow", whole)
    }

    /// The element `name` that holds `children`.
    fn holding(&mut self, name: &str, children: Vec<Built>) -> Built {
        let inside = children.iter().map(|child| child.nested.depth).max();
        let ink = children
            .iter()
            .fold(Rect::EMPTY, |ink, child| ink.union(child.ink()));
        let children = children.into_iter().map(|child| child.nested.element);
        let whole = MathElement::holding(name, children.collect());
        Built {
            nested: Nested::round(whole, inside.unwrap_or(0), &mut self.deep),
            ink: Some(ink),
        }
    }

    /// The elements of a row as one.
    fn one(&mut self, row: Vec<Hung>) -> Built {
        let mut built = self.row(row);
        match built.pop() {
            Some(only) if built.is_empty() => only,
            last => {
                built.extend(last);
                self.holding("mrow", built)
            }
        }
    }

    /// `base` with what hangs on it.
    fn scripted(&mut self, base: Built, scripts: Vec<Script>) -> Built {
        if scripts.is_empty() {
            return base;
        }
        let (before, after): (Vec<Script>, Vec<Script>) =
            scripts.into_iter().partition(|script| script.side.before);
        let (mut ink, mut inside) = (base.ink(), base.nested.depth);
        let sides = [after, before].map(|scripts| -> Vec<Pair> {
            let mut slot = |built: Option<Built>| {
                let built = built?;
                ink = ink.union(built.ink());
                inside = inside.max(built.nested.depth);
                Some(built.nested.element)
            };
            let pairs = self.pairs(scripts).into_iter();
            pairs.map(|(sub, sup)| (slot(sub), slot(sup))).collect()
        });
        let [after, before] = sides;
        let whole = element::scripted(base.nested.element, after, before);
        Built {
            nested: Nested::round(whole, inside, &mut self.deep),
            ink: Some(ink),
        }
    }

    /// The scripts on one side of their base as the pairs they stand in, one
    /// over the other, from the start of the line. A superscript starts where
    /// its base leans to and may reach over the index after it: that is no
    /// index under it.
    fn pairs(&mut self, mut scripts: Vec<Script>) -> Vec<(Option<Built>, Option<Built>)> {
        crate::sort::by(&mut scripts, |a, b| a.from.total_cmp(&b.from));
        let mut pairs: Vec<(Option<Built>, Option<Built>)> = Vec::new();
        let (mut start, mut end) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for script in scripts {
            let built = Some(self.one(script.row));
            let raised = script.side.raised;
            let laps = script.from < if raised { end } else { (start + end) / 2.0 };
            let over = pairs
                .last_mut()
                .filter(|(sub, sup)| laps && if raised { sup.is_none() } else { sub.is_none() });
            match over {
                Some((_, sup)) if raised => *sup = built,
                Some((sub, _)) => *sub = built,
                None if raised => pairs.push((None, built)),
                None => pairs.push((built, None)),
            }
            (start, end) = (script.from, end.max(script.to));
        }
        pairs
    }

    /// The unit at `at` as the token it is.
    fn token(&self, at: usize) -> Built {
        let unit = &self.sheet.units[at];
        let name = match unit.kind {
            Kind::Number => "mn",
            Kind::Letter | Kind::Function | Kind::Symbol => "mi",
            Kind::Word | Kind::Prose => "mtext",
            Kind::Operator | Kind::Punct | Kind::Open | Kind::Close | Kind::Either => "mo",
        };
        let element = if unit.kind == Kind::Letter {
            let text = element::plain(&unit.text);
            // A letter is in the style of its face, but for one that is a
            // character of a style itself, and a lone one is in the italic
            // unless it says it is not.
            let plain = text == unit.text && letters::automatic(&text).is_some();
            match unit.style.filter(|_| plain) {
                Some(Style { bold: true, leans }) => {
                    let variant = if leans {
                        Variant::BoldItalic
                    } else {
                        Variant::Bold
                    };
                    MathElement::token(name, variant.of(&text))
                }
                Some(Style { leans: false, .. }) => {
                    MathElement::token(name, text).with("mathvariant", "normal")
                }
                _ => MathElement::token(name, text),
            }
        } else {
            MathElement::token(name, &unit.text)
        };
        Built {
            nested: Nested { element, depth: 1 },
            ink: Some(unit.ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::units::{Turn, Unit};
    use super::super::zones::find;
    use super::*;
    use tinker_pdf_content::TextPosition;

    fn unit(text: &str, kind: Kind, from: f64, wide: f64, baseline: f64, size: f64) -> Unit {
        Unit {
            chars: vec![TextPosition {
                block: 0,
                line: 0,
                char: 0,
            }],
            text: text.to_owned(),
            kind,
            seed: true,
            style: None,
            from,
            to: from + wide,
            ink: Rect {
                x0: from,
                y0: baseline,
                x1: from + wide,
                y1: baseline + 0.7 * size,
            },
            baseline,
            size,
        }
    }

    fn sheet(units: Vec<Unit>) -> Sheet {
        Sheet {
            turn: Turn::UPRIGHT,
            units,
            bars: Vec::new(),
            posts: Vec::new(),
            axis: 0.25,
        }
    }

    /// What the formula `found` is, as markup without its `math` element, and
    /// whether some of it nests too deep.
    #[track_caller]
    fn markup(sheet: &Sheet, found: &Found) -> (String, bool) {
        let reading = read(sheet, found).expect("in budget");
        let mut out = String::new();
        for element in reading.row.expect("a row") {
            element.write(false, &mut out);
        }
        (out, reading.deep)
    }

    /// The one formula the units are.
    #[track_caller]
    fn tree(units: Vec<Unit>) -> String {
        let sheet = sheet(units);
        let found = find(&sheet);
        assert_eq!(found.len(), 1, "{found:?}");
        markup(&sheet, &found[0]).0
    }

    /// Each unit of `row` after the last, `gap` apart, at one size on one line.
    fn line(row: &[(&str, Kind)], gap: f64, baseline: f64) -> Vec<Unit> {
        let place = |(at, (text, kind)): (usize, &(&str, Kind))| {
            unit(text, *kind, at as f64 * (5.0 + gap), 5.0, baseline, 10.0)
        };
        row.iter().enumerate().map(place).collect()
    }

    /// A bar that may open and may close closes what an operand stands in, and
    /// opens where what is left of its row pairs; one that nothing closes is by
    /// itself.
    #[test]
    fn a_bar_opens_and_closes_by_what_stands_round_it() {
        let bar = ("|", Kind::Either);
        let [a, b] = ["a", "b"].map(|text| (text, Kind::Letter));
        let fenced = |inside: &str| format!("<mrow><mo>|</mo>{inside}<mo>|</mo></mrow>");
        let minus = ("\u{2212}", Kind::Operator);
        for (row, expected) in [
            (vec![bar, a, bar], fenced("<mi>a</mi>")),
            (
                vec![bar, a, bar, bar, b, bar],
                fenced("<mi>a</mi>") + &fenced("<mi>b</mi>"),
            ),
            (
                vec![bar, a, minus, bar, b, bar, bar],
                fenced(&format!(
                    "<mi>a</mi><mo>\u{2212}</mo>{}",
                    fenced("<mi>b</mi>")
                )),
            ),
            (vec![a, bar, b], "<mi>a</mi><mo>|</mo><mi>b</mi>".to_owned()),
            (
                vec![("(", Kind::Open), a, bar, b, (")", Kind::Close)],
                "<mrow><mo>(</mo><mi>a</mi><mo>|</mo><mi>b</mi><mo>)</mo></mrow>".to_owned(),
            ),
            // A partner is looked for inside out, and what has none stands by
            // itself.
            (
                vec![("(", Kind::Open), bar, a, (")", Kind::Close)],
                "<mrow><mo>(</mo><mo>|</mo><mi>a</mi><mo>)</mo></mrow>".to_owned(),
            ),
            (
                vec![a, (")", Kind::Close), ("(", Kind::Open), b],
                "<mi>a</mi><mo>)</mo><mo>(</mo><mi>b</mi>".to_owned(),
            ),
        ] {
            assert_eq!(tree(line(&row, 0.0, 0.0)), expected);
        }
    }

    /// A base holds a pair of scripts one over the other, and what follows them
    /// is another pair; those before it are its own too.
    #[test]
    fn scripts_stand_in_pairs() {
        let index = |text: &str, from: f64, wide: f64, raised: bool| {
            unit(
                text,
                Kind::Letter,
                from,
                wide,
                if raised { 4.0 } else { -2.0 },
                7.0,
            )
        };
        let base = unit("T", Kind::Letter, 20.0, 6.0, 0.0, 10.0);
        let pair = vec![
            base.clone(),
            index("a", 26.0, 3.0, false),
            index("b", 26.5, 8.0, true),
        ];
        assert_eq!(
            tree(pair.clone()),
            "<msubsup><mi>T</mi><mi>a</mi><mi>b</mi></msubsup>"
        );
        let mut more = pair;
        more.push(index("c", 34.8, 3.0, false));
        more.push(index("d", 16.9, 3.0, true));
        assert_eq!(
            tree(more),
            "<mmultiscripts><mi>T</mi><mi>a</mi><mi>b</mi><mi>c</mi><none/>\
             <mprescripts/><none/><mi>d</mi></mmultiscripts>"
        );
    }

    /// Words on one line are one text, with a space where the page has one.
    #[test]
    fn words_side_by_side_are_one_text() {
        let word = |text: &str, from: f64| unit(text, Kind::Prose, from, 9.0, -2.0, 6.0);
        let units = vec![
            unit("E", Kind::Letter, 0.0, 6.0, 0.0, 10.0),
            word("not", 6.2),
            word("in", 16.7),
            word("deed", 25.9),
        ];
        assert_eq!(
            tree(units),
            "<msub><mi>E</mi><mtext>not indeed</mtext></msub>"
        );
    }

    /// Scripts of scripts, and delimiters in delimiters, hundreds deep are read
    /// on a small stack, those past the cap as their tokens.
    #[test]
    fn a_formula_deeper_than_the_cap_is_its_tokens() {
        let tokens = |markup: &str| markup.matches("<mi>").count() + markup.matches("<mo>").count();
        // Each script is smaller by the same share, and the corner they go up
        // to is where the page's own begins, so that all of them are placed as
        // exactly as the first.
        let levels = 900;
        let mut scripts = Vec::new();
        let mut size = 1000.0;
        for _ in 0..levels {
            scripts.push(unit(
                "x",
                Kind::Letter,
                -3.4 * size,
                0.5 * size,
                -3.0 * size,
                size,
            ));
            size *= 0.853;
        }
        let fences = 1_500;
        let mut row = vec![("(", Kind::Open); fences];
        row.push(("x", Kind::Letter));
        row.extend(vec![(")", Kind::Close); fences]);
        for (units, count) in [(scripts, levels), (line(&row, 0.0, 0.0), 2 * fences + 1)] {
            let read = std::thread::Builder::new()
                .stack_size(512 * 1024)
                .spawn(move || {
                    let sheet = sheet(units);
                    let place = |unit: &Unit| Place::of(&sheet, unit, unit.size);
                    let found = Found {
                        units: (0..sheet.units.len()).collect(),
                        places: sheet.units.iter().map(place).collect(),
                        ..Found::default()
                    };
                    markup(&sheet, &found)
                })
                .expect("a thread");
            let (markup, deep) = read.join().expect("it is read");
            assert!(deep);
            assert_eq!(tokens(&markup), count);
            assert!(super::element::canonical(&format!("<math>{markup}</math>")).is_some());
        }
    }
}
