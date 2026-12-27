//! A formula's glyphs as the tree they were laid out from
//! (`docs/design/math-extraction.md`, "The tree").
//!
//! What stands on a row is an **atom**: a token, or what has been read as one
//! thing already, a fraction or a radical ([`super::frames`]). A smaller atom
//! that stands raised or lowered beside a larger one is its script, one centred
//! over it or under it its limit, and a row of them hangs on the base it stands
//! nearest to. The smallest are hung first, so that a script holds its own
//! scripts by the time it is hung, and what hangs on nothing is the formula's
//! own row.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_unicode::math::letters::{self, Variant};
use tinker_pdf_unicode::math::operators::{entry, Form};

use super::element::{self, MathElement, Nested, Pair};
use super::frames::within;
use super::units::{Bar, Kind, Rect, Sheet, Style, Unit};
use super::zones::{
    pairs, tuck, Found, Overrun, Place, AFTER_BASE, BY_OPERAND, BY_OPERATOR, FROM_OPERATOR,
    FROM_OTHER, ON_AXIS, ON_BASELINE, SCRIPT,
};

/// How much larger than the smallest of them a size may be and still be the
/// same.
pub(super) const ONE_SIZE: f64 = 1.05;

/// The smallest a script is that is one size down from its base.
const ONE_DOWN: f64 = 0.58;

/// How far apart two units of one script stand at most, in ems of their own.
const WITHIN_SCRIPT: f64 = 1.0;

/// How far from its base's baseline a script stands at least, in ems of the
/// base.
const SHIFTED: f64 = 0.08;

/// How far a limit may be off the middle of what it is of, in ems of that: a
/// large operator that leans has the one over it to its right and the one under
/// it to its left.
const OFF_CENTRE: f64 = 0.2;
const OFF_LEANING: f64 = 0.4;

/// And how far where nothing leans: a face centres the two exactly.
const CENTRED: f64 = 0.05;

/// How much nearer to an operator that limits are set on than to anything else
/// one that hangs on it is, in ems.
const ON_OTHER: f64 = 0.3;

/// How much nearer to what follows it than to what it follows a script stands
/// that is before its base and not after one, in ems of the base, and how much
/// nearer to an operator than to an operand one that hangs on it, but for one
/// that starts where the operator ends.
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

/// The widest between a base and a superscript that starts where it ends, and
/// one that is a fraction, which has a space before its bar.
const AGAINST: f64 = 0.02;
const AGAINST_BAR: f64 = 0.12;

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
    let mut reader = Reader::new(sheet, found);
    reader.read_frames()?;
    let left = reader.free();
    let mut lines = reader.settle(&left)?;
    // A bar that is no part of anything says what this does not read.
    let unread = reader.rules.iter().any(|rule| !rule.read);
    let line = lines.pop().filter(|_| lines.is_empty() && !unread);
    let row = line.map(|line| {
        let row = reader.row(line.row).into_iter();
        let row = row.map(|built| built.nested.element).collect();
        element::with_limits_held(row, found.display)
    });
    Ok(Reading {
        row,
        deep: reader.deep,
    })
}

/// What stands on a row.
#[derive(Clone, Debug)]
pub(super) struct Atom {
    pub(super) place: Place,
    /// The smallest and the largest size its row may be set at, where it says
    /// no more: a fraction's, whose parts may be a size smaller.
    pub(super) between: Option<(f64, f64)>,
    /// The box of all it draws.
    pub(super) ink: Rect,
    pub(super) what: What,
}

/// What an atom is.
#[derive(Clone, Debug)]
pub(super) enum What {
    /// A token, by its place among the sheet's units.
    Unit(usize),
    /// What has been read as one thing already.
    Built(Nested),
}

/// A bar of the formula, and whether it has been read as part of something.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rule {
    pub(super) bar: Bar,
    pub(super) read: bool,
}

/// A row of atoms, each with what hangs on it, and where all of it stands.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) row: Vec<Hung>,
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) size: f64,
    pub(super) baseline: f64,
    pub(super) span: (f64, f64),
}

/// Where a script stands along the row of its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Along {
    Before,
    After,
    /// On the middle of the base, as a limit does, or, where `whole`, on that of
    /// the base with what hangs beside it.
    Centred {
        whole: bool,
    },
}

/// Where a script stands: along its base's row, and over it or under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Side {
    along: Along,
    raised: bool,
}

/// An atom with what hangs on it.
#[derive(Clone, Debug)]
pub(super) struct Hung {
    pub(super) atom: usize,
    pub(super) scripts: Vec<Script>,
    /// Where all of it starts and ends, and its foot and its top.
    pub(super) from: f64,
    pub(super) to: f64,
    span: (f64, f64),
    /// How many rows it is, each a script of the last.
    levels: usize,
}

impl Hung {
    /// The row furthest over it on its middle, or under it where not `over`.
    pub(super) fn limit(&self, over: bool) -> Option<&Script> {
        let limits = self.scripts.iter().filter(|script| {
            matches!(script.side.along, Along::Centred { .. }) && script.side.raised == over
        });
        limits.max_by(|a, b| {
            let order = a.baseline.total_cmp(&b.baseline);
            if over {
                order
            } else {
                order.reverse()
            }
        })
    }
}

/// A row that hangs on a base.
#[derive(Clone, Debug)]
pub(super) struct Script {
    side: Side,
    from: f64,
    to: f64,
    /// Whether it starts where its base ends or as far on as that leans, and
    /// whether the base is an operator, which has no more than one pair.
    against: bool,
    on_operator: bool,
    baseline: f64,
    pub(super) row: Vec<Hung>,
}

impl Script {
    /// Whether it stands beside its base, and not over it or under it.
    fn is_beside(&self) -> bool {
        !matches!(self.side.along, Along::Centred { .. })
    }
}

/// The foot and the top of two things together.
fn spanning(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// Whether `chain` starts where `base` ends, or as far on as it leans.
fn is_against(base: &Atom, chain: &Chain) -> bool {
    let is_fraction = chain.up_to > chain.size;
    let widest = if is_fraction { AGAINST_BAR } else { AGAINST };
    let size = base.place.sizes.0;
    let (end, leans) = (base.place.to, base.ink.x1);
    (end - AGAINST * size..=end.max(leans) + widest * size).contains(&chain.from)
}

/// Atoms of one size side by side on one line, by their places among those
/// being read.
#[derive(Clone, Debug)]
struct Chain {
    members: Vec<usize>,
    from: f64,
    to: f64,
    size: f64,
    /// The largest their row may be set at: larger than `size` for a fraction
    /// by itself.
    up_to: f64,
    /// The baseline they stand on, or would for their axis.
    baseline: f64,
    /// The foot and the top of all of them, with what hangs on them.
    span: (f64, f64),
}

/// A part of a row that hangs on a base of its own: that by its place, on which
/// side of it, and how far from it.
type Part = (Chain, usize, Side, f64);

/// An element with what the ones round it have to know of it.
#[derive(Clone, Debug, Default)]
pub(super) struct Built {
    pub(super) nested: Nested,
    ink: Option<Rect>,
}

impl Built {
    /// An operator the page draws as something else than its character.
    pub(super) fn operator(text: &str) -> Built {
        Built {
            nested: Nested {
                element: MathElement::token("mo", text),
                depth: 1,
            },
            ink: None,
        }
    }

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
    /// Whether it grew to the height of what it encloses.
    tall: bool,
}

pub(super) struct Reader<'a> {
    pub(super) sheet: &'a Sheet,
    pub(super) atoms: Vec<Atom>,
    /// Whether each atom is part of another.
    pub(super) taken: Vec<bool>,
    /// Whether each atom is a mark over or under something that is still to be
    /// read, and so no part of what is read before it.
    pub(super) waits: Vec<bool>,
    /// The delimiter that closes each of the formula's that open and are closed,
    /// and those that do.
    pub(super) closed: BTreeMap<usize, usize>,
    pub(super) closes: BTreeSet<usize>,
    /// The atoms whose size a table on their row says: that of its entries, but
    /// for one set small beside others on the row.
    pub(super) tables: BTreeSet<usize>,
    pub(super) rules: Vec<Rule>,
    /// The sizes of the atoms being read, the smallest first, those that are
    /// one size once.
    sizes: Vec<f64>,
    /// How many more comparisons the formula may ask for.
    budget: usize,
    deep: bool,
}

impl<'a> Reader<'a> {
    fn new(sheet: &'a Sheet, found: &Found) -> Reader<'a> {
        let atoms = found.units.iter().zip(&found.places);
        let atoms = atoms.map(|(unit, place)| Atom {
            place: *place,
            between: None,
            ink: sheet.units[*unit].ink,
            what: What::Unit(*unit),
        });
        let rules = found.bars.iter().map(|bar| Rule {
            bar: sheet.bars[*bar],
            read: false,
        });
        Reader {
            sheet,
            atoms: atoms.collect(),
            taken: vec![false; found.units.len()],
            waits: vec![false; found.units.len()],
            closed: BTreeMap::new(),
            closes: BTreeSet::new(),
            tables: BTreeSet::new(),
            rules: rules.collect(),
            sizes: Vec::new(),
            budget: (sheet.held.max_math_glyphs).saturating_mul(sheet.held.max_math_glyphs),
            deep: false,
        }
    }

    pub(super) fn spend(&mut self, work: usize) -> Result<(), Overrun> {
        self.budget = self.budget.checked_sub(work).ok_or(Overrun)?;
        Ok(())
    }

    /// The atoms that are part of no other and wait for none.
    pub(super) fn free(&self) -> Vec<usize> {
        let atoms = 0..self.atoms.len();
        let is_free = |at: &usize| !self.taken[*at] && !self.waits[*at];
        atoms.filter(is_free).collect()
    }

    /// The token the atom at `at` is, where it is one.
    pub(super) fn unit(&self, at: usize) -> Option<&'a Unit> {
        match self.atoms[at].what {
            What::Unit(unit) => self.sheet.units.get(unit),
            What::Built(_) => None,
        }
    }

    /// Puts `whole`, which holds the rows `lines` and after them `last`, in the
    /// place of those and of the atom `part`: at `place`, in a row whose size is
    /// `between` two where it does not say.
    pub(super) fn enclose(
        &mut self,
        whole: MathElement,
        part: Option<usize>,
        lines: Vec<Line>,
        last: Option<Built>,
        (place, between): (Place, Option<(f64, f64)>),
    ) {
        let mut taken: Vec<usize> = lines.iter().flat_map(|line| within(&line.row)).collect();
        taken.extend(part);
        if between.is_some() && matches!(&lines[..], [line] if self.holds_table(line)) {
            self.tables.insert(self.atoms.len());
        }
        let mut children = Vec::new();
        for line in lines {
            // The one element that is a row itself.
            if whole.name == "msqrt" {
                children.extend(self.row(line.row));
            } else {
                children.push(self.one(line.row));
            }
        }
        children.extend(last);
        let built = self.holding(whole, children);
        self.replace(taken, built, (place, between));
    }

    /// Whether a table on the row `line` says how large that is.
    pub(super) fn holds_table(&self, line: &Line) -> bool {
        line.row.iter().any(|on| self.tables.contains(&on.atom))
    }

    /// Puts `built` in the place of the atoms `taken`: at `place`, in a row whose
    /// size is `between` two where it does not say.
    pub(super) fn replace(
        &mut self,
        taken: Vec<usize>,
        built: Built,
        (place, between): (Place, Option<(f64, f64)>),
    ) {
        for at in taken {
            self.taken[at] = true;
        }
        let ink = Rect {
            x0: place.from,
            y0: place.span.0,
            x1: place.to,
            y1: place.span.1,
        };
        self.atoms.push(Atom {
            place,
            between,
            ink,
            what: What::Built(built.nested),
        });
        self.taken.push(false);
        self.waits.push(false);
    }

    /// Hangs the smaller of the atoms `ids` on the larger they belong to and
    /// hands back the lines that are left, from the top.
    pub(super) fn settle(&mut self, ids: &[usize]) -> Result<Vec<Line>, Overrun> {
        self.size_up(ids, None)?;
        self.settle_sized(ids)
    }

    /// The same of what stands in the rows of a grid, which are all as large: a
    /// fraction that is one by itself is as large as the others and not as its
    /// parts, and a table is as large as its entries.
    pub(super) fn settle_rows(&mut self, ids: &[usize]) -> Result<Vec<Line>, Overrun> {
        let atoms = ids.iter().map(|at| &self.atoms[*at]).filter(|atom| {
            atom.between.is_none() && !atom.place.kind.is_fence() && !atom.place.radical
        });
        let largest = atoms.map(|atom| atom.place.sizes.0).fold(0.0, f64::max);
        self.size_up(ids, Some(largest))?;
        self.settle_sized(ids)
    }

    /// [`Reader::settle`] once each of the atoms `ids` is as large as its row.
    fn settle_sized(&mut self, ids: &[usize]) -> Result<Vec<Line>, Overrun> {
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
        let mut lines: Vec<Line> = self
            .chains(&left, &[], &live)?
            .into_iter()
            .map(|chain| {
                let row = chain.members.iter().filter_map(|at| live[*at].take());
                Line {
                    row: row.collect(),
                    from: chain.from,
                    to: chain.to,
                    size: chain.size,
                    baseline: chain.baseline,
                    span: chain.span,
                }
            })
            .collect();
        crate::sort::by(&mut lines, |a, b| b.baseline.total_cmp(&a.baseline));
        Ok(lines)
    }

    /// Finds how large the row is that each of the atoms `ids` that does not
    /// say so stands on: as large as the nearest of the others on its axis. A
    /// fraction by itself is on a row as large as its parts, and two delimiters,
    /// which may enclose one, are on that of the largest between them by then: a
    /// script may stand as high as their axis. Where all of them are on rows that
    /// are as large as `rows`, a fraction is as well.
    fn size_up(&mut self, ids: &[usize], rows: Option<f64>) -> Result<(), Overrun> {
        for at in ids {
            if let Some((low, high)) = self.atoms[*at].between {
                self.spend(3 * ids.len() + self.atoms.len())?;
                let says = |other: &Atom| other.between.is_none();
                let is_larger = || match rows {
                    Some(size) => ONE_SIZE * low < size && !self.tables.contains(at),
                    None => self.holds_as_large(*at, ids, low),
                };
                let size = match self.size_on_axis(*at, ids, (low, high), says) {
                    Some(size) => size,
                    None if is_larger() => self.next_size(low).min(high),
                    None => low,
                };
                self.atoms[*at].place.sizes = (size, size);
            }
        }
        for (at, partner) in self.fences(ids)? {
            self.spend(ids.len())?;
            let high = self.atoms[at].place.sizes.1;
            let between = partner.and_then(|close| self.size_between(at, close, ids));
            for at in std::iter::once(at).chain(partner) {
                let nearest = || self.size_on_axis(at, ids, (0.0, high), |_| true);
                if let Some(size) = between.or_else(nearest) {
                    self.atoms[at].place.sizes.0 = size.min(high);
                }
            }
        }
        Ok(())
    }

    /// The delimiters among the atoms `ids`, as [`pairs`] has them.
    pub(super) fn fences(&mut self, ids: &[usize]) -> Result<Vec<(usize, Option<usize>)>, Overrun> {
        let units = ids.iter().filter_map(|at| Some((*at, self.unit(*at)?)));
        let units: Vec<(usize, &Unit)> = units.collect();
        pairs(units.into_iter(), |work| self.spend(work))
    }

    /// The size of the largest of `ids` that stands between the delimiters at
    /// `open` and `close` on their axis.
    fn size_between(&self, open: usize, close: usize, ids: &[usize]) -> Option<f64> {
        let [left, right] = [open, close].map(|at| &self.atoms[at].place);
        let between = ids.iter().map(|at| &self.atoms[*at].place).filter(|other| {
            other.middle() > left.to
                && other.middle() < right.from
                && !other.kind.is_fence()
                && !other.radical
                && other.sizes.0 <= ONE_SIZE * left.sizes.1
                && (other.axis - left.axis).abs() <= ON_AXIS * other.sizes.0
        });
        between.map(|other| other.sizes.0).max_by(f64::total_cmp)
    }

    /// Whether a script or a limit hangs on the fraction at `at`, or on the
    /// delimiters about it, that is as large as its parts are, `low`, so that it
    /// is on a row of a larger size.
    fn holds_as_large(&self, at: usize, ids: &[usize], low: f64) -> bool {
        let place = &self.atoms[at].place;
        let others = || ids.iter().map(|other| &self.atoms[*other]);
        let near = |gap: f64| (-0.1 * low..=0.5 * low).contains(&gap);
        let closes = others().filter(|other| {
            let Place { kind, span, .. } = &other.place;
            matches!(kind, Kind::Close | Kind::Either)
                && (span.0..=span.1).contains(&place.axis)
                && near(other.place.from - place.to)
        });
        let end = closes.map(|other| other.place.to).fold(place.to, f64::max);
        let middle = (place.from + place.to) / 2.0;
        others().any(|other| {
            let Atom {
                place: next, ink, ..
            } = other;
            let as_large = next.sizes.0 <= ONE_SIZE * low && next.sizes.0 > SCRIPT * low;
            let over = (ink.y0 - place.span.1).max(place.span.0 - ink.y1);
            let centred = (ink.mid_x() - middle).abs() <= OFF_CENTRE * low;
            as_large
                && !next.kind.is_fence()
                && (next.axis - place.axis).abs() > place.off_axis() * low
                && (near(next.from - end) || (centred && near(over)))
        })
    }

    /// The size in the formula that has scripts as large as `size`, or one that
    /// a face would give such.
    pub(super) fn next_size(&self, size: f64) -> f64 {
        let atoms = self.atoms.iter().filter(|atom| {
            atom.between.is_none() && !atom.place.kind.is_fence() && !atom.place.radical
        });
        let sizes = atoms.map(|atom| atom.place.sizes.0);
        let larger = sizes.filter(|other| (ONE_DOWN * other..=SCRIPT * other).contains(&size));
        larger.min_by(f64::total_cmp).unwrap_or(size / 0.7)
    }

    /// The size of the one nearest the atom at `at` of those of `ids` that
    /// stand on its axis, that `says` picks and that are as large as `between`
    /// two; a delimiter and a radical sign are of any size.
    fn size_on_axis(
        &self,
        at: usize,
        ids: &[usize],
        (low, high): (f64, f64),
        says: impl Fn(&Atom) -> bool,
    ) -> Option<f64> {
        let place = &self.atoms[at].place;
        let others = ids.iter().map(|other| &self.atoms[*other]);
        let others = others
            .filter(|other| !other.place.kind.is_fence() && !other.place.radical && says(other));
        let apart = |other: &Place| (other.from - place.to).max(place.from - other.to);
        let nearest = others
            .map(|other| &other.place)
            .filter(|other| {
                let size = other.sizes.0;
                ONE_SIZE * size >= low
                    && size <= ONE_SIZE * high
                    && (other.axis - place.axis).abs() <= ON_AXIS * size
            })
            .min_by(|a, b| apart(a).total_cmp(&apart(b)));
        nearest.map(|other| other.sizes.0)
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
            let whole = self.base(&chain, live)?;
            let parts = self.divided(&chain, live)?;
            // The limits of neighbours that touch stand nearer to those than
            // all of them do to anything, and one that is as long as several
            // operators would hold them apart.
            let furthest = parts.iter().map(|(.., cost)| *cost).fold(0.0, f64::max);
            let on_operator = |at: usize| {
                let base = live[at].as_ref();
                base.is_some_and(|base| self.atoms[base.atom].place.limits >= FROM_OPERATOR)
            };
            let several = parts.len() > 1 && parts.iter().all(|(_, base, ..)| on_operator(*base));
            match whole {
                Some((base, side, cost)) if parts.is_empty() || (cost <= furthest && !several) => {
                    self.put(chain, base, side, live);
                }
                None if parts.is_empty() => left.push(chain),
                _ => {
                    for (part, base, side, _) in parts {
                        self.put(part, base, side, live);
                    }
                }
            }
        }
        Ok(left)
    }

    /// Hangs `chain` on the one of `live` at `base`.
    fn put(&mut self, chain: Chain, base: usize, side: Side, live: &mut [Option<Hung>]) {
        let members = chain.members.iter();
        let row = members.filter_map(|at| live[*at].take()).collect();
        let row = self.within(row);
        if let Some(base) = &mut live[base] {
            let atom = &self.atoms[base.atom];
            let against = is_against(atom, &chain);
            let on_operator = atom.place.limits >= FROM_OPERATOR;
            base.from = base.from.min(chain.from);
            base.to = base.to.max(chain.to);
            base.span = spanning(base.span, chain.span);
            let levels = row.iter().map(|hung| hung.levels + 1);
            base.levels = levels.fold(base.levels, usize::max);
            base.scripts.push(Script {
                side,
                from: chain.from,
                to: chain.to,
                against,
                on_operator,
                baseline: chain.baseline,
                row,
            });
        }
    }

    /// `chain` as the parts that each stand on the middle of a base of their
    /// own, as the limits of two sums side by side do, with how far from it each
    /// is; none where some of it does not, or where it is on one base alone.
    fn divided(&mut self, chain: &Chain, live: &[Option<Hung>]) -> Result<Vec<Part>, Overrun> {
        self.spend(live.len())?;
        // The bases whose middles it goes across, from its start, by the rows
        // they are on.
        let mut bases: Vec<(f64, usize)> = Vec::new();
        for (at, base) in live.iter().enumerate() {
            let Some(base) = base else {
                continue;
            };
            let place = &self.atoms[base.atom].place;
            if place.takes(chain.size) && (chain.from..=chain.to).contains(&place.middle()) {
                bases.push((place.middle(), at));
            }
        }
        crate::sort::by(&mut bases, |a, b| a.0.total_cmp(&b.0));
        let mut rows: Vec<Vec<(f64, usize)>> = Vec::new();
        for (middle, at) in bases {
            self.spend(rows.len())?;
            let place = |at: usize| live[at].as_ref().map(|hung| &self.atoms[hung.atom].place);
            let on_row = |row: &&mut Vec<(f64, usize)>| {
                let last = row.last().and_then(|(_, last)| place(*last));
                last.zip(place(at))
                    .is_some_and(|(last, own)| last.is_on_row(own))
            };
            match rows.iter_mut().find(on_row) {
                Some(row) => row.push((middle, at)),
                None => rows.push(vec![(middle, at)]),
            }
        }
        let mut nearest: Option<(f64, Vec<Part>)> = None;
        for row in rows.iter().filter(|row| row.len() > 1) {
            let parts = self.divided_by(chain, row, live)?;
            let cost = parts.iter().map(|part| part.3).fold(0.0, f64::max);
            if !parts.is_empty() && nearest.as_ref().is_none_or(|(least, _)| cost < *least) {
                nearest = Some((cost, parts));
            }
        }
        Ok(nearest.map_or(Vec::new(), |(_, parts)| parts))
    }

    /// `chain` as the parts that each stand on the middle of one of `bases`,
    /// which stand on one row, each with where its middle is.
    fn divided_by(
        &mut self,
        chain: &Chain,
        bases: &[(f64, usize)],
        live: &[Option<Hung>],
    ) -> Result<Vec<Part>, Overrun> {
        let mut parts = Vec::new();
        let mut rest = &chain.members[..];
        for (middle, base) in bases.iter().copied() {
            self.spend(rest.len())?;
            let hung = |at: &usize| live[*at].as_ref();
            let (Some(first), Some(on)) = (rest.first().and_then(hung), hung(&base)) else {
                continue;
            };
            // A part that starts here ends as far on the other side of it.
            let end = 2.0 * middle - first.from;
            let off = |at: &usize| hung(at).map_or(f64::INFINITY, |hung| (hung.to - end).abs());
            let last = (0..rest.len()).min_by(|a, b| off(&rest[*a]).total_cmp(&off(&rest[*b])));
            let (own, after) = rest.split_at(last.map_or(0, |last| last + 1));
            let Some(part) = self.joined(own, live) else {
                continue;
            };
            if let Some((side, cost)) = self.over(&part, on) {
                parts.push((part, base, side, cost));
                rest = after;
            }
        }
        if !rest.is_empty() {
            parts.clear();
        }
        Ok(parts)
    }

    /// The atoms `members`, side by side on one line, as that line.
    fn joined(&self, members: &[usize], live: &[Option<Hung>]) -> Option<Chain> {
        let mut members = members
            .iter()
            .filter_map(|at| Some(self.alone(*at, live[*at].as_ref()?)));
        let mut whole = members.next()?;
        for next in members {
            whole.members.extend(next.members);
            whole.to = whole.to.max(next.to);
            whole.up_to = whole.up_to.min(next.up_to);
            whole.span = spanning(whole.span, next.span);
        }
        Some(whole)
    }

    /// A row that is about to hang on another: itself, or, where scripts of
    /// scripts go on deeper than is read, all of it on one row.
    fn within(&mut self, row: Vec<Hung>) -> Vec<Hung> {
        let deepest = self.sheet.held.max_math_depth;
        if row.iter().all(|hung| hung.levels < deepest) {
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
                    chain.up_to = chain.up_to.min(next.up_to);
                    chain.span = spanning(chain.span, next.span);
                }
                None => chains.push(next),
            }
        }
        Ok(chains)
    }

    /// `hung`, which stands at `at`, as a line of its own.
    fn alone(&self, at: usize, hung: &Hung) -> Chain {
        let Atom { place, between, .. } = &self.atoms[hung.atom];
        let size = place.sizes.0;
        Chain {
            members: vec![at],
            from: hung.from,
            to: hung.to,
            size,
            up_to: between.map_or(size, |(_, high)| high),
            baseline: place.line(self.sheet.axis),
            span: hung.span,
        }
    }

    /// Whether `next`, on the line of `chain` after a space, is of another row
    /// for what stands between the two: a larger atom it is a script of, or,
    /// where no operator explains the space, one of their own size that ends
    /// there on the other side of the base, as an index between two others does
    /// and the longer one of a pair. Not where the two end a limit, whose middle
    /// is that of the operator.
    fn is_parted(
        &self,
        chain: &Chain,
        next: &Chain,
        own: &[usize],
        larger: &[usize],
        live: &[Option<Hung>],
    ) -> bool {
        let size = next.size;
        // A bar with another it closes, or that closes it, does no more than the
        // one.
        let kind = |chain: &Chain| {
            let last = chain.members.last().and_then(|at| live[*at].as_ref());
            last.map(|last| match self.atoms[last.atom].place.kind {
                Kind::Either if self.closed.contains_key(&last.atom) => Kind::Open,
                Kind::Either if self.closes.contains(&last.atom) => Kind::Close,
                kind => kind,
            })
        };
        let ends = |kind: Kind| kind.is_operand() || matches!(kind, Kind::Close | Kind::Either);
        let starts = |kind: Kind| kind.is_operand() || matches!(kind, Kind::Open | Kind::Either);
        let operands = kind(chain).is_some_and(ends) && kind(next).is_some_and(starts);
        let spaced = !operands && next.from - chain.to <= BY_OPERATOR * size;
        let hung = |at: &usize| live[*at].as_ref();
        // An operator as far from what follows it as from what it follows ends no
        // row, whatever stands near the space.
        let last = chain.members.len().checked_sub(2);
        let last = last.and_then(|at| hung(&chain.members[at]).zip(hung(&chain.members[at + 1])));
        let infix = last.is_some_and(|(before, last)| {
            let spaces = (last.from - before.to, next.from - chain.to);
            self.atoms[last.atom].place.kind == Kind::Operator
                && (spaces.0 - spaces.1).abs() <= CENTRED * size
        });
        let lap = if infix { 0.0 } else { LAP * size };
        let (from, to) = (chain.to - lap, next.from + lap);
        let both = Chain {
            members: Vec::new(),
            to: next.to,
            span: spanning(chain.span, next.span),
            ..*chain
        };
        let is_limit = |other: &Hung| {
            let Atom { place, ink, .. } = &self.atoms[other.atom];
            let middle = (both.from + both.to) / 2.0;
            let off = (place.middle() - middle).abs();
            place.limits >= FROM_OPERATOR
                && off.min((ink.mid_x() - middle).abs()) <= CENTRED * place.em()
                && self.over(&both, other).is_some()
        };
        if larger.iter().filter_map(hung).any(is_limit) {
            return false;
        }
        let between = |other: &&Hung| {
            let place = &self.atoms[other.atom].place;
            place.from >= from && place.to <= to
        };
        let ends = |other: &&Hung| other.to > chain.to && other.to <= to;
        larger.iter().filter_map(hung).filter(between).any(|other| {
            let stands = |row: &Chain, along: Along| {
                let side = self.beside(row, other);
                side.is_some_and(|(side, _)| side.along == along)
            };
            // The two sides of a base are lowered together, and nothing is drawn
            // over its end.
            stands(next, Along::After)
                && next.from >= other.to - LAP * size
                && (self.reaches(next, other)
                    || (stands(chain, Along::Before) && self.reaches(chain, other)))
        }) || (!spaced
            && own.iter().filter_map(hung).filter(ends).any(|other| {
                let place = &self.atoms[other.atom].place;
                let line = place.baseline.unwrap_or(place.axis);
                (0.15 * size..=1.6 * size).contains(&(line - chain.baseline).abs())
            }))
    }

    /// What the row `chain` hangs on, by its place in `live`, on which side of
    /// it, and how far from it.
    fn base(
        &mut self,
        chain: &Chain,
        live: &[Option<Hung>],
    ) -> Result<Option<(usize, Side, f64)>, Overrun> {
        self.spend(live.len())?;
        let hangs = live.iter().enumerate().filter_map(|(at, base)| {
            let base = base.as_ref()?;
            let ways = [self.hangs(chain, base), self.over(chain, base)];
            let nearest = ways.into_iter().flatten();
            let (side, cost) = nearest.min_by(|a, b| a.1.total_cmp(&b.1))?;
            Some((at, side, cost))
        });
        Ok(hangs.min_by(|a, b| a.2.total_cmp(&b.2)))
    }

    /// The side of `base` that `chain` hangs beside, if it does, and how far from
    /// it that is, in ems.
    fn hangs(&self, chain: &Chain, base: &Hung) -> Option<(Side, f64)> {
        let (side, cost) = self.beside(chain, base)?;
        // What stands on the two sides of a base is raised or lowered together,
        // as far as the taller of them asks for.
        let level = |script: &Script| {
            script.is_beside()
                && (script.baseline - chain.baseline).abs() <= ON_BASELINE * chain.size
        };
        if base.scripts.iter().any(level) {
            return Some((side, cost));
        }
        self.reaches(chain, base)
            .then(|| (side, cost + self.strained(chain, base)))
    }

    /// Whether `chain` is raised or lowered no further than `base` reaches, with
    /// its limits: what hangs on it puts it further off.
    fn reaches(&self, chain: &Chain, base: &Hung) -> bool {
        let (mut foot, mut top) = self.atoms[base.atom].place.height(self.sheet.axis);
        if !base.scripts.iter().all(Script::is_beside) {
            (foot, top) = spanning((foot, top), base.span);
        }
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
        let near = operand || is_against(atom, chain);
        let penalty = if near { 0.0 } else { ON_OPERATOR }
            + if self.skips(chain.up_to, size) {
                SKIPPED
            } else {
                0.0
            };
        let (after, before) = (penalty + cost(after), BEFORE + cost(before));
        let side = |along| Side {
            along,
            raised: shift > 0.0,
        };
        if is_after && !(is_before && before < after) {
            Some((side(Along::After), after))
        } else {
            is_before.then_some((side(Along::Before), before))
        }
    }

    /// The side of `base` that `chain` stands over or under it on, as its limit
    /// does, and how far from it that is, in ems.
    fn over(&self, chain: &Chain, base: &Hung) -> Option<(Side, f64)> {
        let atom = &self.atoms[base.atom];
        let place = &atom.place;
        let em = place.em();
        if place.limits == 0.0 || !place.takes(chain.size) {
            return None;
        }
        let raised = chain.span.0 + chain.span.1 > atom.ink.y0 + atom.ink.y1;
        let gap = |(foot, top): (f64, f64)| {
            if raised {
                chain.span.0 - top
            } else {
                foot - chain.span.1
            }
        };
        // Over the base alone, or over what is there already.
        let gap = [gap((atom.ink.y0, atom.ink.y1)), gap(base.span)]
            .into_iter()
            .filter(|gap| (-0.1 * em..=place.limits * em).contains(gap))
            .min_by(f64::total_cmp)?;
        let middle = (chain.from + chain.to) / 2.0;
        let off = |from: f64, to: f64| ((from + to) / 2.0 - middle).abs();
        let own = off(atom.ink.x0, atom.ink.x1).min(off(place.from, place.to));
        // Over the base with its script stands no other one of its scripts,
        // which starts where the base ends.
        let beside = base.scripts.iter().any(Script::is_beside);
        let whole = if beside && !is_against(atom, chain) {
            off(base.from, base.to)
        } else {
            f64::INFINITY
        };
        let furthest = if place.grows { OFF_LEANING } else { OFF_CENTRE };
        let off = own.min(whole);
        let other = if place.limits > FROM_OTHER {
            0.0
        } else {
            ON_OTHER
        };
        let skipped = if self.skips(chain.up_to, place.sizes.0) {
            SKIPPED
        } else {
            0.0
        };
        (off <= furthest * em).then(|| {
            let along = Along::Centred { whole: whole < own };
            let cost = (off + gap.max(0.0)) / em + other + skipped;
            (Side { along, raised }, cost)
        })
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

    /// Where a row stands as one thing: on the baseline of what says where its
    /// own is, or on the axis of what does not, and how large it may be where
    /// nothing on it says.
    pub(super) fn stand(&self, line: &Line) -> (Place, Option<(f64, f64)>) {
        let atoms = || line.row.iter().map(|hung| &self.atoms[hung.atom]);
        let says = |atom: &&Atom| atom.between.is_none() && !atom.place.grows;
        let between = atoms().filter_map(|atom| atom.between);
        let between = between.reduce(|a, b| (a.0.max(b.0), a.1.min(b.1)));
        let exact = atoms().find(says).map(|atom| atom.place);
        let any = atoms().next().map(|atom| atom.place);
        let mut place = Place {
            kind: Kind::Symbol,
            from: line.from,
            to: line.to,
            sizes: (line.size, line.size),
            baseline: Some(line.baseline),
            axis: line.baseline + self.sheet.axis * line.size,
            span: line.span,
            grows: false,
            radical: false,
            leads: false,
            limits: FROM_OTHER,
        };
        let between = between.filter(|(low, high)| exact.is_none() && low <= high);
        if let Some(on) = exact.or(any) {
            place.axis = on.axis;
            // How far under the axis the baseline is, its size says.
            let line = on.baseline.filter(|_| between.is_none());
            place.baseline = line.map(|_| on.line(self.sheet.axis));
        }
        (place, between)
    }

    /// The atom at `at` as an element.
    pub(super) fn built(&mut self, at: usize) -> Built {
        let ink = self.atoms[at].ink;
        match &mut self.atoms[at].what {
            What::Unit(unit) => {
                let unit = *unit;
                self.token(unit)
            }
            What::Built(nested) => Built {
                nested: std::mem::take(nested),
                ink: Some(ink),
            },
        }
    }

    /// The elements side by side on a row, each delimiter with its partner and
    /// what stands between them as one.
    pub(super) fn row(&mut self, row: Vec<Hung>) -> Vec<Built> {
        let ahead = self.bars_ahead(&row);
        let mut out: Vec<Built> = Vec::new();
        let mut open: Vec<Opened<'a>> = Vec::new();
        // Whether what stands last ends an operand, and, where it is text,
        // where that ends.
        let mut operand = false;
        let mut text: Option<f64> = None;
        for (hung, ahead) in row.into_iter().zip(ahead) {
            let text_to = text.take();
            let mut token = self.built(hung.atom);
            let tall = {
                let place = &self.atoms[hung.atom].place;
                place.kind.is_fence() && place.is_tall()
            };
            if tall {
                token.nested.element = token.nested.element.with("stretchy", "true");
            }
            let Some(unit) = self.unit(hung.atom) else {
                let whole = self.scripted(token, hung.scripts);
                out.push(whole);
                operand = true;
                continue;
            };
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
                    let group = self.group(&mut out, &opened, token, (unit.size, tall));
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
                    tall,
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
    /// same follow it at its depth, and it stands against what follows it, or
    /// that is a matrix, which has a space beside it.
    fn bars_ahead(&self, row: &[Hung]) -> Vec<bool> {
        // How many of each have been seen at each depth, from the end.
        let mut seen: Vec<Vec<(&str, usize)>> = vec![Vec::new()];
        let mut ahead = vec![false; row.len()];
        let mut next = f64::INFINITY;
        for (at, hung) in row.iter().enumerate().rev() {
            let Some(unit) = self.unit(hung.atom) else {
                let is_grid = self.atoms[hung.atom].place.grows;
                next = if is_grid {
                    f64::NEG_INFINITY
                } else {
                    hung.from
                };
                continue;
            };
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
        (size, tall): (f64, bool),
    ) -> Built {
        let mut whole = out.split_off(opened.at);
        let content = whole
            .iter()
            .skip(1)
            .fold(Rect::EMPTY, |ink, built| ink.union(built.ink()));
        let slack = OUTGROWN * size.max(opened.size);
        let outgrown = |fence: Rect| content.y1 > fence.y1 + slack || content.y0 < fence.y0 - slack;
        let grew = opened.tall || tall || !(outgrown(opened.ink) && outgrown(close.ink()));
        whole.push(close);
        let last = whole.len() - 1;
        for at in [0, last] {
            if !grew {
                let fence = std::mem::take(&mut whole[at].nested.element);
                whole[at].nested.element = fence.with("stretchy", "false");
            }
        }
        self.holding(MathElement::holding("mrow", Vec::new()), whole)
    }

    /// `element` round what nests `inside` deep ([`Nested::round`]).
    fn round(&mut self, element: MathElement, inside: usize) -> Nested {
        let deepest = self.sheet.held.max_math_depth;
        Nested::round(element, inside, deepest, &mut self.deep)
    }

    /// `whole` holding `children`.
    pub(super) fn holding(&mut self, mut whole: MathElement, children: Vec<Built>) -> Built {
        let inside = children.iter().map(|child| child.nested.depth).max();
        let ink = children
            .iter()
            .fold(Rect::EMPTY, |ink, child| ink.union(child.ink()));
        let children = children.into_iter().map(|child| child.nested.element);
        whole.children = children.collect();
        Built {
            nested: self.round(whole, inside.unwrap_or(0)),
            ink: Some(ink),
        }
    }

    /// The elements of a row as one.
    pub(super) fn one(&mut self, row: Vec<Hung>) -> Built {
        let mut built = self.row(row);
        match built.pop() {
            Some(only) if built.is_empty() => only,
            last => {
                built.extend(last);
                self.holding(MathElement::holding("mrow", Vec::new()), built)
            }
        }
    }

    /// `base` with what hangs on it: its limits, its scripts, and the limits of
    /// all of that.
    fn scripted(&mut self, base: Built, scripts: Vec<Script>) -> Built {
        let (beside, centred): (Vec<Script>, Vec<Script>) =
            scripts.into_iter().partition(Script::is_beside);
        let (outer, inner) = centred
            .into_iter()
            .partition(|script| script.side.along == Along::Centred { whole: true });
        let base = self.limited(base, inner);
        let base = self.flanked(base, beside);
        self.limited(base, outer)
    }

    /// `base` with the limits `centred` over it and under it, the nearest first.
    fn limited(&mut self, mut base: Built, mut centred: Vec<Script>) -> Built {
        crate::sort::by(&mut centred, |a, b| a.baseline.total_cmp(&b.baseline));
        let (over, mut under): (Vec<Script>, Vec<Script>) =
            centred.into_iter().partition(|script| script.side.raised);
        under.reverse();
        let (mut over, mut under) = (over.into_iter(), under.into_iter());
        loop {
            let (low, high) = (under.next(), over.next());
            let name = match (&low, &high) {
                (Some(_), Some(_)) => "munderover",
                (Some(_), None) => "munder",
                (None, Some(_)) => "mover",
                (None, None) => return base,
            };
            let mut children = vec![base];
            for limit in [low, high].into_iter().flatten() {
                children.push(self.one(limit.row));
            }
            base = self.holding(MathElement::holding(name, Vec::new()), children);
        }
    }

    /// `base` with the scripts `beside` it.
    fn flanked(&mut self, base: Built, beside: Vec<Script>) -> Built {
        if beside.is_empty() {
            return base;
        }
        let (before, after): (Vec<Script>, Vec<Script>) = beside
            .into_iter()
            .partition(|script| script.side.along == Along::Before);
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
            nested: self.round(whole, inside),
            ink: Some(ink),
        }
    }

    /// The scripts on one side of their base as the pairs they stand in, one
    /// over the other, from the start of the line. A superscript starts where
    /// its base leans to, which may be past the end of the index under it, and
    /// may reach over the index after it: that is no index under it.
    fn pairs(&mut self, mut scripts: Vec<Script>) -> Vec<(Option<Built>, Option<Built>)> {
        crate::sort::by(&mut scripts, |a, b| a.from.total_cmp(&b.from));
        let mut pairs: Vec<(Option<Built>, Option<Built>)> = Vec::new();
        let (mut start, mut end) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for script in scripts {
            let built = Some(self.one(script.row));
            let raised = script.side.raised;
            let laps = script.on_operator
                || if raised {
                    script.against || script.from < end
                } else {
                    script.from < (start + end) / 2.0
                };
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
pub(super) mod tests {
    use super::super::units::{Turn, Unit};
    use super::super::zones::find;
    use super::*;
    use tinker_pdf_content::TextPosition;

    pub(in crate::math) fn unit(
        text: &str,
        kind: Kind,
        from: f64,
        wide: f64,
        baseline: f64,
        size: f64,
    ) -> Unit {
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
            held: crate::ReadingLimits::DEFAULT,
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

    /// What `units` and `bars` are together, each delimiter and each radical sign
    /// among them on a row ten large, and whether some of it nests too deep;
    /// `None` where it is not read.
    pub(in crate::math) fn together(units: Vec<Unit>, bars: Vec<Bar>) -> Option<(String, bool)> {
        let sheet = Sheet {
            bars,
            ..sheet(units)
        };
        let place = |unit: &Unit| Place::of(&sheet, unit, 10.0);
        let found = Found {
            units: (0..sheet.units.len()).collect(),
            places: sheet.units.iter().map(place).collect(),
            bars: (0..sheet.bars.len()).collect(),
            ..Found::default()
        };
        let reading = read(&sheet, &found).expect("in budget");
        let mut out = String::new();
        for element in reading.row? {
            element.write(false, &mut out);
        }
        Some((out, reading.deep))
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

    /// The limits of operators side by side go on into one another where they are
    /// wider than those, and each is of the operator it is centred on.
    #[test]
    fn the_limits_of_neighbours_are_told_apart() {
        let sums = |count: u8| {
            let mut units = Vec::new();
            for at in 0..count {
                let from = 14.0 * f64::from(at);
                let mut sum = unit("\u{2211}", Kind::Operator, from + 2.0, 10.0, 0.0, 10.0);
                (sum.ink.y0, sum.ink.y1) = (-3.0, 10.0);
                units.push(sum);
                for (text, over) in [("i", 0.0), ("=", 4.6), ("1", 9.2)] {
                    let kind = match text {
                        "i" => Kind::Letter,
                        "=" => Kind::Operator,
                        _ => Kind::Number,
                    };
                    units.push(unit(text, kind, from + over, 4.6, -10.0, 7.0));
                }
            }
            let end = 14.0 * f64::from(count);
            units.push(unit("x", Kind::Letter, end, 6.0, 0.0, 10.0));
            tree(units)
        };
        let sum = "<munder><mo>\u{2211}</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow></munder>";
        for count in [1, 2, 3] {
            assert_eq!(sums(count), sum.repeat(count.into()) + "<mi>x</mi>");
        }
    }

    /// A space in the row under a sum, or in a script, is that of its operator, or
    /// after its comma, though a letter of another row ends where it is: what has
    /// the middle of the operator is its limit whole, and an operator that is as
    /// far from what is before it as from what is after it ends no row.
    #[test]
    fn a_row_with_a_letter_under_its_space_is_one_row() {
        let script = |text: &str, kind: Kind, from: f64, baseline: f64| {
            unit(
                text,
                kind,
                from,
                if kind == Kind::Letter { 3.5 } else { 2.0 },
                baseline,
                7.0,
            )
        };
        let lines = |units: Vec<Unit>| {
            let sheet = sheet(units);
            let place = |unit: &Unit| Place::of(&sheet, unit, unit.size);
            let found = Found {
                units: (0..sheet.units.len()).collect(),
                places: sheet.units.iter().map(place).collect(),
                ..Found::default()
            };
            let mut reader = Reader::new(&sheet, &found);
            let ids = reader.free();
            let lines = reader.settle(&ids).expect("in budget");
            let lines = lines.into_iter().map(|line| {
                let mut out = String::new();
                for built in reader.row(line.row) {
                    built.nested.element.write(false, &mut out);
                }
                out
            });
            lines.collect::<Vec<String>>()
        };
        let mut sum = unit("\u{2211}", Kind::Operator, 10.0, 10.0, 10.0, 10.0);
        (sum.ink.y0, sum.ink.y1) = (7.0, 20.0);
        let limit = vec![
            sum,
            script("j", Kind::Letter, 9.0, 0.0),
            script(",", Kind::Punct, 12.5, 0.0),
            script("k", Kind::Letter, 17.0, 0.0),
            unit("y", Kind::Letter, 13.5, 5.0, -7.0, 10.0),
        ];
        let row = "<mrow><mi>j</mi><mo>,</mo><mi>k</mi></mrow>";
        assert_eq!(
            lines(limit),
            [
                format!("<munder><mo>\u{2211}</mo>{row}</munder>"),
                "<mi>y</mi>".to_owned()
            ]
        );
        let power = vec![
            unit("q", Kind::Letter, 16.0, 5.0, 3.0, 10.0),
            unit("x", Kind::Letter, 5.0, 5.0, -7.0, 10.0),
            script("a", Kind::Letter, 10.0, -3.0),
            script("+", Kind::Operator, 15.5, -3.0),
            script("b", Kind::Letter, 19.5, -3.0),
        ];
        let row = "<mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>";
        assert_eq!(
            lines(power),
            [
                "<mi>q</mi>".to_owned(),
                format!("<msup><mi>x</mi>{row}</msup>")
            ]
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
