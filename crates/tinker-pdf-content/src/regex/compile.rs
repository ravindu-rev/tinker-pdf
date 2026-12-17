//! The compiler: a pattern's tree into a Thompson automaton
//! (`docs/design/regex-search.md`, "The program").
//!
//! Two walks, neither of them recursive, so a tree as deep as the nesting cap
//! allows costs heap rather than stack. The first **lowers** the tree: groups
//! unwrapped, a concatenation's empty items dropped and its concatenations
//! flattened, a repetition of nothing made nothing, and each class's ranges
//! read once. After it every node but an empty alternative writes at least
//! one state, so the second walk, which **writes** the program backwards from
//! the match state, does work in proportion to the states it writes — a
//! counted repetition writes its body once a copy — and stops at
//! [`MAX_PATTERN_STATES`] having written at most the cap.

use std::collections::BTreeMap;

use super::fold::{image, table_longer, table_one, Images, Table};
use super::{Assertion, ClassMember, Shorthand, Syntax, MAX_PATTERN_STATES};
use crate::search::Fold;
use crate::words::member;

include!(concat!(env!("OUT_DIR"), "/classes.rs"));

/// One state of a program. A state that reads a character names the state
/// after it; the others are taken without reading one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// The character `c`, then `next`.
    Char { c: char, next: u32 },
    /// Any one character, then `next`.
    Any { next: u32 },
    /// One character of the program's class `class`, then `next`; or, where
    /// the character begins one of the class's longer images, `tail`, the
    /// first of the states that read the rest of it ([`NONE`] for a class
    /// with none). The longer image is preferred.
    Class { class: u32, next: u32, tail: u32 },
    /// The character after the `depth` characters of a longer image of the
    /// program's class `class` read so far — the line's last `depth`
    /// characters — where it ends that image, then `next`; or, where it
    /// begins a longer one still, `deeper` ([`NONE`] at the last depth). The
    /// longer image is preferred.
    Tail {
        class: u32,
        depth: u32,
        next: u32,
        deeper: u32,
    },
    /// A zero-width assertion, then `next` where it holds.
    Assert { assertion: Assertion, next: u32 },
    /// Two ways on, `first` preferred.
    Split { first: u32, second: u32 },
    /// No way on: where an optional copy that consumed nothing ends.
    Fail,
    /// The pattern has matched.
    Match,
}

/// No state: where a class has no longer image to read on into.
pub(super) const NONE: u32 = u32::MAX;

/// A compiled pattern: its states, the classes its class states read, and
/// the state a search enters first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Program {
    /// Every state, the match state first.
    pub(super) states: Vec<State>,
    /// How many characters before the one being read a state may look back
    /// at: one fewer than the longest of its classes' longer images, and 0
    /// for a program with none.
    pub(super) reach: usize,
    /// The distinct classes, each once however many states read it.
    pub(super) classes: Vec<Class>,
    /// The state a search enters at each position it starts at.
    pub(super) start: u32,
    /// Whether a state asserts `\b` or `\B`, so that a line's word boundaries
    /// are worth computing.
    pub(super) reads_boundaries: bool,
    /// For each state, a bit for each [`Way`] the assertions can stand at a
    /// position, set where the match state is reached from it there without
    /// reading a character.
    ends: Vec<u8>,
}

/// How the four assertions stand at a position: whether it is the line's
/// start, its end, and one of its word boundaries, a bit each — one of eight
/// ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Way(u8);

impl Way {
    /// The way of a position that is the line's start, its end and a word
    /// boundary as the three say.
    pub(super) fn of(start: bool, end: bool, boundary: bool) -> Way {
        Way(u8::from(start) | u8::from(end) << 1 | u8::from(boundary) << 2)
    }

    /// Whether `assertion` holds at a position that stands this way.
    pub(super) fn holds(self, assertion: Assertion) -> bool {
        match assertion {
            Assertion::LineStart => self.0 & 1 != 0,
            Assertion::LineEnd => self.0 & 2 != 0,
            Assertion::WordBoundary => self.0 & 4 != 0,
            Assertion::NotWordBoundary => self.0 & 4 == 0,
        }
    }
}

impl Program {
    /// The number of states.
    pub(super) fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether the match state is reached from `state`, at a position that
    /// stands `way`, without reading a character.
    pub(super) fn ends_from(&self, state: u32, way: Way) -> bool {
        self.ends
            .get(state as usize)
            .is_some_and(|ways| ways & (1 << way.0) != 0)
    }

    /// The states after `state` where it reads `c`, in the order they are
    /// preferred: none where it does not read `c` — or reads no character at
    /// all — and two where `c` both begins or goes on with a longer image of
    /// a class and is a whole image of it. `before` is what the line read
    /// before `c`, the last character last, at least [`Program::reach`] of
    /// it where the line has that many.
    pub(super) fn read(&self, state: u32, c: char, before: &[char]) -> [Option<u32>; 2] {
        let Some(&state) = self.states.get(state as usize) else {
            return [None, None];
        };
        match state {
            State::Char { c: wanted, next } => [(wanted == c).then_some(next), None],
            State::Any { next } => [Some(next), None],
            State::Class { class, next, tail } => {
                let Some(class) = self.classes.get(class as usize) else {
                    return [None, None];
                };
                let longer = (tail != NONE && class.extends(&[], c).1).then_some(tail);
                [longer, class.contains(c).then_some(next)]
            }
            State::Tail {
                class,
                depth,
                next,
                deeper,
            } => {
                let (Some(class), Some(read)) = (
                    self.classes.get(class as usize),
                    before
                        .len()
                        .checked_sub(depth as usize)
                        .and_then(|from| before.get(from..)),
                ) else {
                    return [None, None];
                };
                let (ends, goes_on) = class.extends(read, c);
                [
                    (goes_on && deeper != NONE).then_some(deeper),
                    ends.then_some(next),
                ]
            }
            _ => [None, None],
        }
    }
}

/// A table of code point ranges, sorted and merged.
pub(super) type Ranges = &'static [(u32, u32)];

/// The bit a shorthand sets in [`Class::shorthands`], and the table it reads,
/// complemented where it is `\D`, `\W` or `\S`.
const SHORTHANDS: [(u8, Table, bool); 6] = [
    (1, Table::Digit, false),
    (2, Table::Digit, true),
    (4, Table::Word, false),
    (8, Table::Word, true),
    (16, Table::Space, false),
    (32, Table::Space, true),
];

/// The bit of [`SHORTHANDS`] a shorthand sets.
fn bit(shorthand: Shorthand) -> u8 {
    match shorthand {
        Shorthand::Digit => 1,
        Shorthand::NotDigit => 2,
        Shorthand::Word => 4,
        Shorthand::NotWord => 8,
        Shorthand::Space => 16,
        Shorthand::NotSpace => 32,
    }
}

/// A class as the program reads it in one fold (`docs/design/regex-search.md`,
/// "Folding a pattern"): the one-character images of the characters and
/// ranges its members name, sorted and merged; the shorthands it names, whose
/// tables' images are read where they are kept rather than copied in; and,
/// for a class that is not negated, the images of several characters its
/// characters, ranges and shorthands fold to. Each part is searched by
/// bisection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Class {
    /// Whether it is written `[^…]`: it matches what is no member's image.
    negated: bool,
    /// The one-character images of the characters and ranges its members
    /// name, as code points.
    ranges: Vec<(u32, u32)>,
    /// The shorthands it names, one bit each.
    shorthands: u8,
    /// The fold its shorthands' tables are read in, by its index.
    fold: u8,
    /// The images of several characters of its members, sorted, each once:
    /// none for a negated class, in whose complement such an image takes no
    /// part.
    longer: Vec<Box<[char]>>,
}

impl Class {
    /// The class `[…]`, or `[^…]` where `negated`, of `members`, folded as
    /// `fold` folds a page's text.
    fn of(negated: bool, members: &[ClassMember], fold: Fold) -> Class {
        let mut images = Images::default();
        let mut shorthands = 0u8;
        for member in members {
            match *member {
                ClassMember::Char(c) => images.add_char(c, fold),
                ClassMember::Range(first, last) => {
                    images.add_range(u32::from(first), u32::from(last), fold);
                }
                ClassMember::Shorthand(shorthand) => {
                    shorthands |= bit(shorthand);
                    // A shorthand stands for each character of its table,
                    // and a complemented one for none of them.
                    if let Some(&(_, table, false)) =
                        SHORTHANDS.iter().find(|(b, ..)| *b == bit(shorthand))
                    {
                        images
                            .longer
                            .extend(table_longer(table, fold).iter().cloned());
                    }
                }
            }
        }
        let images = images.finished();
        Class {
            negated,
            ranges: images.one,
            shorthands,
            // Four folds, so the index fits.
            fold: u8::try_from(fold.index()).unwrap_or(0),
            longer: if negated { Vec::new() } else { images.longer },
        }
    }

    /// The fold the class was folded in.
    fn fold(&self) -> Fold {
        Fold::ALL
            .get(usize::from(self.fold))
            .copied()
            .unwrap_or(Fold::Exact)
    }

    /// Whether the class matches `c`, one character of the folded text.
    pub(super) fn contains(&self, c: char) -> bool {
        let code = u32::from(c);
        let fold = self.fold();
        let named = member(&self.ranges, code)
            || SHORTHANDS.iter().any(|&(bit, table, complement)| {
                self.shorthands & bit != 0 && member(table_one(table, fold), code) != complement
            });
        named != self.negated
    }

    /// The most characters of its longer images, 0 where it has none.
    fn longest(&self) -> usize {
        self.longer
            .iter()
            .map(|image| image.len())
            .max()
            .unwrap_or(0)
    }

    /// Whether `read` and then `c` are one of its longer images, and whether
    /// they begin one longer still.
    pub(super) fn extends(&self, read: &[char], c: char) -> (bool, bool) {
        let mut wanted = Vec::with_capacity(read.len() + 1);
        wanted.extend_from_slice(read);
        wanted.push(c);
        let from = self.longer.partition_point(|image| image[..] < wanted[..]);
        let (mut ends, mut goes_on) = (false, false);
        for image in self.longer.get(from..).unwrap_or(&[]) {
            if !image.starts_with(&wanted) {
                break;
            }
            if image.len() == wanted.len() {
                ends = true;
            } else {
                goes_on = true;
                break;
            }
        }
        (ends, goes_on)
    }
}

/// Ranges sorted and merged, overlapping and adjacent ones joined, so that a
/// bisection finds a code point in one range or none.
pub(super) fn merged(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (first, last) in ranges {
        match out.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = (*end).max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// The program `syntax` compiles to in `fold` — every character it names
/// taken to its image, as a page's text is folded — or `None` where it would
/// pass [`MAX_PATTERN_STATES`].
pub(super) fn compile(syntax: &Syntax, fold: Fold) -> Option<Program> {
    let mut classes = Classes::default();
    let mut reads_boundaries = false;
    let root = lower(syntax, fold, &mut classes, &mut reads_boundaries);
    let mut writer = Writer {
        states: Vec::new(),
        fail: None,
    };
    let written = writer.write(&root);
    dismantle(root);
    let start = written?;
    let ends = ends(&writer.states);
    let reach = classes
        .list
        .iter()
        .map(|class| class.longest().saturating_sub(1))
        .max()
        .unwrap_or(0);
    Some(Program {
        states: writer.states,
        reach,
        classes: classes.list,
        start,
        reads_boundaries,
        ends,
    })
}

/// For each state, the [`Way`]s a position can stand at which the match state
/// is reached from it without reading: each way's set found backwards from
/// the match state, along splits and the assertions that hold that way.
fn ends(states: &[State]) -> Vec<u8> {
    // Each state's predecessors that reach it without reading, with the
    // assertion the way between them passes, if any.
    let mut before: Vec<Vec<(u32, Option<Assertion>)>> = vec![Vec::new(); states.len()];
    let mut add = |to: u32, from: usize, assertion: Option<Assertion>| {
        if let (Some(list), Ok(from)) = (before.get_mut(to as usize), u32::try_from(from)) {
            list.push((from, assertion));
        }
    };
    for (at, state) in states.iter().enumerate() {
        match *state {
            State::Split { first, second } => {
                add(first, at, None);
                add(second, at, None);
            }
            State::Assert { assertion, next } => add(next, at, Some(assertion)),
            _ => {}
        }
    }
    let mut ends = vec![0u8; states.len()];
    let mut queue: Vec<u32> = Vec::new();
    for way in 0..8u8 {
        let bit = 1u8 << way;
        queue.clear();
        for (at, state) in states.iter().enumerate() {
            if *state == State::Match {
                if let (Some(slot), Ok(at)) = (ends.get_mut(at), u32::try_from(at)) {
                    *slot |= bit;
                    queue.push(at);
                }
            }
        }
        while let Some(state) = queue.pop() {
            for &(from, assertion) in before.get(state as usize).into_iter().flatten() {
                if assertion.is_some_and(|assertion| !Way(way).holds(assertion)) {
                    continue;
                }
                if let Some(slot) = ends.get_mut(from as usize) {
                    if *slot & bit == 0 {
                        *slot |= bit;
                        queue.push(from);
                    }
                }
            }
        }
    }
    ends
}

/// The tree as it is written: what a node of [`Syntax`] means, with nothing
/// that writes no state but an empty alternative.
#[derive(Debug)]
enum Node {
    /// Nothing: an empty alternative, or the whole of a pattern that matches
    /// only the empty string.
    Empty,
    /// A literal.
    Char(char),
    /// `.`.
    Any,
    /// A class, by its index among the program's classes, and how many
    /// states read the rest of its longer images: one fewer than its longest.
    Class { class: u32, tails: u32 },
    /// A zero-width assertion.
    Assert(Assertion),
    /// Two or more items, none empty and none a concatenation.
    Concat(Vec<Node>),
    /// Two or more alternatives, the first preferred.
    Alternate(Vec<Node>),
    /// A repetition of something that writes a state, at least once.
    Repeat {
        inner: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        /// Whether `inner` can match without consuming a character.
        nullable: bool,
    },
}

/// The distinct classes a program reads, each once.
#[derive(Default)]
struct Classes {
    list: Vec<Class>,
    index: BTreeMap<Class, u32>,
}

impl Classes {
    /// `class`'s index, the class added where it is new.
    fn intern(&mut self, class: Class) -> u32 {
        if let Some(&at) = self.index.get(&class) {
            return at;
        }
        // At most one class for each class the pattern writes, which the
        // length cap holds far below `u32::MAX`.
        let at = u32::try_from(self.list.len()).unwrap_or(u32::MAX);
        self.index.insert(class.clone(), at);
        self.list.push(class);
        at
    }
}

/// `syntax` lowered into the tree the writer reads in `fold`, on an explicit
/// stack, its classes added to `classes`; `reads_boundaries` set where it
/// asserts `\b` or `\B`.
fn lower(syntax: &Syntax, fold: Fold, classes: &mut Classes, reads_boundaries: &mut bool) -> Node {
    enum Step<'a> {
        /// A node to lower.
        Enter(&'a Syntax),
        /// A node whose items have been lowered, onto `done`.
        Exit(&'a Syntax),
    }
    let mut steps = vec![Step::Enter(syntax)];
    // Each node lowered, with whether it can match without consuming.
    let mut done: Vec<(Node, bool)> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(node) => match node {
                Syntax::Empty => done.push((Node::Empty, true)),
                // A literal is its image: one character, several in a row, or
                // none, which matches the empty string.
                Syntax::Char(c) => {
                    let mut folded = Vec::new();
                    image(*c, fold, &mut folded);
                    let node = match folded.as_slice() {
                        [] => Node::Empty,
                        [one] => Node::Char(*one),
                        several => Node::Concat(several.iter().copied().map(Node::Char).collect()),
                    };
                    done.push((node, folded.is_empty()));
                }
                Syntax::Any => done.push((Node::Any, false)),
                Syntax::Class { negated, members } => {
                    let class = Class::of(*negated, members, fold);
                    let tails = u32::try_from(class.longest().saturating_sub(1)).unwrap_or(0);
                    let class = classes.intern(class);
                    done.push((Node::Class { class, tails }, false));
                }
                Syntax::Assert(assertion) => {
                    if matches!(
                        assertion,
                        Assertion::WordBoundary | Assertion::NotWordBoundary
                    ) {
                        *reads_boundaries = true;
                    }
                    done.push((Node::Assert(*assertion), true));
                }
                Syntax::Group(inner) => steps.push(Step::Enter(inner)),
                Syntax::Concat(items) | Syntax::Alternate(items) => {
                    steps.push(Step::Exit(node));
                    steps.extend(items.iter().rev().map(Step::Enter));
                }
                Syntax::Repeat { inner, .. } => {
                    steps.push(Step::Exit(node));
                    steps.push(Step::Enter(inner));
                }
            },
            Step::Exit(node) => {
                let lowered = match node {
                    Syntax::Concat(items) => {
                        let parts = done.split_off(done.len().saturating_sub(items.len()));
                        let nullable = parts.iter().all(|(_, nullable)| *nullable);
                        let mut flat = Vec::with_capacity(parts.len());
                        for (part, _) in parts {
                            match part {
                                Node::Empty => {}
                                Node::Concat(inner) => flat.extend(inner),
                                other => flat.push(other),
                            }
                        }
                        let node = if flat.len() > 1 {
                            Node::Concat(flat)
                        } else {
                            flat.pop().unwrap_or(Node::Empty)
                        };
                        (node, nullable)
                    }
                    Syntax::Alternate(items) => {
                        let parts = done.split_off(done.len().saturating_sub(items.len()));
                        let nullable = parts.iter().any(|(_, nullable)| *nullable);
                        let mut alternatives: Vec<Node> =
                            parts.into_iter().map(|(part, _)| part).collect();
                        let node = if alternatives.len() > 1 {
                            Node::Alternate(alternatives)
                        } else {
                            alternatives.pop().unwrap_or(Node::Empty)
                        };
                        (node, nullable)
                    }
                    Syntax::Repeat {
                        min, max, greedy, ..
                    } => {
                        let (inner, nullable) = done.pop().unwrap_or((Node::Empty, true));
                        if matches!(inner, Node::Empty) || *max == Some(0) {
                            // Nothing repeated, or nothing at all: the empty
                            // string, whatever the count.
                            dismantle(inner);
                            (Node::Empty, true)
                        } else {
                            let repeat = Node::Repeat {
                                inner: Box::new(inner),
                                min: *min,
                                max: *max,
                                greedy: *greedy,
                                nullable,
                            };
                            (repeat, *min == 0 || nullable)
                        }
                    }
                    // Only the three kinds above are ever pushed to exit.
                    _ => (Node::Empty, true),
                };
                done.push(lowered);
            }
        }
    }
    done.pop().map_or(Node::Empty, |(node, _)| node)
}

/// Drops `root` a node at a time, so that a tree as deep as the nesting cap
/// allows is not dropped by a recursion as deep.
fn dismantle(root: Node) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node {
            Node::Concat(items) | Node::Alternate(items) => stack.extend(items),
            Node::Repeat { inner, .. } => stack.push(*inner),
            _ => {}
        }
    }
}

/// The program as it is written, backwards from its match state.
struct Writer {
    states: Vec<State>,
    /// The failure state, written the first time an optional copy needs it.
    fail: Option<u32>,
}

/// What the writer does next. Each `Write` leaves the entry of what it wrote
/// on the stack of entries; the others take entries from it and leave one.
enum Task<'a> {
    /// Write `node`, continuing into the state given.
    Write(&'a Node, u32),
    /// A concatenation's item at the index given was written, its entry on
    /// the stack: write the item before it, continuing into that entry.
    Concat(&'a [Node], usize),
    /// An alternation's alternatives were written, their entries on the
    /// stack in order: join them by splits, the first preferred.
    Alternate(usize),
    /// A loop's body was written from state `from` on, continuing into the
    /// split reserved for the loop, whose ways are the body and `exit`.
    Loop {
        split: u32,
        exit: u32,
        greedy: bool,
        nullable: bool,
        from: usize,
    },
    /// `remaining` optional copies of `inner` are still to be written, each
    /// leaving to `exit`; the entry the next one continues into is on the
    /// stack.
    Optional {
        inner: &'a Node,
        exit: u32,
        greedy: bool,
        nullable: bool,
        remaining: u32,
    },
    /// An optional copy's body was written from state `from` on, continuing
    /// into `next`, its entry on the stack: write the split that takes it or
    /// leaves to `exit`.
    Skip {
        exit: u32,
        next: u32,
        greedy: bool,
        nullable: bool,
        from: usize,
    },
    /// `remaining` copies of `inner` the count requires are still to be
    /// written, the entry the next one continues into on the stack.
    Required { inner: &'a Node, remaining: u32 },
}

impl Writer {
    /// Appends `state`, or `None` where the program would pass the cap.
    fn push(&mut self, state: State) -> Option<u32> {
        if self.states.len() >= MAX_PATTERN_STATES {
            return None;
        }
        let at = u32::try_from(self.states.len()).ok()?;
        self.states.push(state);
        Some(at)
    }

    /// The failure state, written where it is not yet.
    fn fail(&mut self) -> Option<u32> {
        if let Some(fail) = self.fail {
            return Some(fail);
        }
        let fail = self.push(State::Fail)?;
        self.fail = Some(fail);
        Some(fail)
    }

    /// Writes the match state and `root` before it, returning the state a
    /// search enters first, or `None` where the program would pass the cap.
    fn write(&mut self, root: &Node) -> Option<u32> {
        let matched = self.push(State::Match)?;
        let mut tasks = vec![Task::Write(root, matched)];
        let mut entries: Vec<u32> = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Write(node, next) => match node {
                    Node::Empty => entries.push(next),
                    Node::Char(c) => entries.push(self.push(State::Char { c: *c, next })?),
                    Node::Any => entries.push(self.push(State::Any { next })?),
                    Node::Class { class, tails } => {
                        // The states that read the rest of a longer image,
                        // the deepest first, so each names the one after it.
                        let mut tail = NONE;
                        for depth in (1..=*tails).rev() {
                            tail = self.push(State::Tail {
                                class: *class,
                                depth,
                                next,
                                deeper: tail,
                            })?;
                        }
                        entries.push(self.push(State::Class {
                            class: *class,
                            next,
                            tail,
                        })?);
                    }
                    Node::Assert(assertion) => entries.push(self.push(State::Assert {
                        assertion: *assertion,
                        next,
                    })?),
                    Node::Concat(items) => {
                        let last = items.len().checked_sub(1)?;
                        tasks.push(Task::Concat(items, last));
                        tasks.push(Task::Write(items.get(last)?, next));
                    }
                    Node::Alternate(alternatives) => {
                        tasks.push(Task::Alternate(alternatives.len()));
                        // The first alternative is written first, so its
                        // entry is the deepest of theirs on the stack.
                        for alternative in alternatives.iter().rev() {
                            tasks.push(Task::Write(alternative, next));
                        }
                    }
                    Node::Repeat {
                        inner,
                        min,
                        max: None,
                        greedy,
                        nullable,
                    } => {
                        // The loop's split is reserved first, for its body
                        // continues into it; its ways are set once the body
                        // is written.
                        let split = self.push(State::Split {
                            first: next,
                            second: next,
                        })?;
                        tasks.push(Task::Required {
                            inner,
                            remaining: *min,
                        });
                        tasks.push(Task::Loop {
                            split,
                            exit: next,
                            greedy: *greedy,
                            nullable: *nullable,
                            from: self.states.len(),
                        });
                        tasks.push(Task::Write(inner, split));
                    }
                    Node::Repeat {
                        inner,
                        min,
                        max: Some(max),
                        greedy,
                        nullable,
                    } => {
                        tasks.push(Task::Required {
                            inner,
                            remaining: *min,
                        });
                        tasks.push(Task::Optional {
                            inner,
                            exit: next,
                            greedy: *greedy,
                            nullable: *nullable,
                            remaining: max.saturating_sub(*min),
                        });
                        // The last optional copy continues where the
                        // repetition does.
                        entries.push(next);
                    }
                },
                Task::Concat(items, index) => {
                    if index > 0 {
                        let next = entries.pop()?;
                        tasks.push(Task::Concat(items, index - 1));
                        tasks.push(Task::Write(items.get(index - 1)?, next));
                    }
                }
                Task::Alternate(count) => {
                    let ways = entries.split_off(entries.len().checked_sub(count)?);
                    let (&last, earlier) = ways.split_last()?;
                    let mut entry = last;
                    for &way in earlier.iter().rev() {
                        entry = self.push(State::Split {
                            first: way,
                            second: entry,
                        })?;
                    }
                    entries.push(entry);
                }
                Task::Loop {
                    split,
                    exit,
                    greedy,
                    nullable,
                    from,
                } => {
                    let body = entries.pop()?;
                    let body = if nullable {
                        self.fresh(from, body, split)?
                    } else {
                        body
                    };
                    let (first, second) = if greedy { (body, exit) } else { (exit, body) };
                    *self.states.get_mut(split as usize)? = State::Split { first, second };
                    entries.push(split);
                }
                Task::Optional {
                    inner,
                    exit,
                    greedy,
                    nullable,
                    remaining,
                } => {
                    if remaining > 0 {
                        let next = *entries.last()?;
                        entries.pop();
                        tasks.push(Task::Optional {
                            inner,
                            exit,
                            greedy,
                            nullable,
                            remaining: remaining - 1,
                        });
                        tasks.push(Task::Skip {
                            exit,
                            next,
                            greedy,
                            nullable,
                            from: self.states.len(),
                        });
                        tasks.push(Task::Write(inner, next));
                    }
                }
                Task::Skip {
                    exit,
                    next,
                    greedy,
                    nullable,
                    from,
                } => {
                    let body = entries.pop()?;
                    let body = if nullable {
                        self.fresh(from, body, next)?
                    } else {
                        body
                    };
                    let (first, second) = if greedy { (body, exit) } else { (exit, body) };
                    entries.push(self.push(State::Split { first, second })?);
                }
                Task::Required { inner, remaining } => {
                    if remaining > 0 {
                        let next = entries.pop()?;
                        tasks.push(Task::Required {
                            inner,
                            remaining: remaining - 1,
                        });
                        tasks.push(Task::Write(inner, next));
                    }
                }
            }
        }
        entries.pop()
    }

    /// The way into an iteration of the body written from state `from` to
    /// the end — entered at `entry`, continuing into `next` — that fails if
    /// the iteration consumes nothing: the states of the body reached from
    /// `entry` without reading, each written again, a way between two of them
    /// moved onto their copies, a way out of the body to `next` going to the
    /// failure state instead, and a way into a state that reads going to that
    /// state as written, since once it has read the iteration has consumed
    /// and goes on as the body is written. The way in, or `None` where the
    /// program would pass the cap.
    ///
    /// Which way an iteration went in by is so written into the state it is
    /// in, and a state is the whole of what decides how a thread goes on: so
    /// a thread dropped because another entered its state where it stands
    /// loses nothing, at whatever depth the repetitions nest.
    fn fresh(&mut self, from: usize, entry: u32, next: u32) -> Option<u32> {
        let end = self.states.len();
        let within = |state: u32| (from..end).contains(&(state as usize));
        // The states of the body taken without reading that `entry` reaches
        // without reading, in the order they are first reached, and where
        // each is among them.
        let mut reached: Vec<u32> = Vec::new();
        let mut place = vec![u32::MAX; end.checked_sub(from)?];
        let mut stack = vec![entry];
        while let Some(state) = stack.pop() {
            if !within(state) {
                continue;
            }
            let ways = match *self.states.get(state as usize)? {
                State::Split { first, second } => [Some(first), Some(second)],
                State::Assert { next, .. } => [Some(next), None],
                _ => continue,
            };
            let slot = place.get_mut(state as usize - from)?;
            if *slot != u32::MAX {
                continue;
            }
            *slot = u32::try_from(reached.len()).ok()?;
            reached.push(state);
            stack.extend(ways.into_iter().flatten());
        }
        let fail = self.fail()?;
        let first = u32::try_from(self.states.len()).ok()?;
        let moved = |state: u32| -> u32 {
            if state == next {
                return fail;
            }
            let copied = within(state)
                .then(|| place.get(state as usize - from))
                .flatten()
                .filter(|&&at| at != u32::MAX)
                .and_then(|&at| first.checked_add(at));
            copied.unwrap_or(state)
        };
        let copies: Vec<State> = reached
            .iter()
            .filter_map(|&state| match *self.states.get(state as usize)? {
                State::Split { first, second } => Some(State::Split {
                    first: moved(first),
                    second: moved(second),
                }),
                State::Assert { assertion, next } => Some(State::Assert {
                    assertion,
                    next: moved(next),
                }),
                _ => None,
            })
            .collect();
        for state in copies {
            self.push(state)?;
        }
        Some(moved(entry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regex::SearchPattern;

    /// The program `pattern` compiles to with case and accents significant,
    /// which folds nothing.
    fn program(pattern: &str) -> Program {
        let syntax = SearchPattern::parse(pattern)
            .unwrap_or_else(|error| panic!("{pattern:?}: {error}"))
            .syntax()
            .clone();
        compile(&syntax, Fold::Exact).expect("it parsed, so it compiles")
    }

    /// **The program's size is what the module documentation counts**: a
    /// state for each literal, class, `.` and assertion, a split for each
    /// alternation and each quantifier's choice, the match state, and a
    /// counted repetition written out — `x+` as `x` and `x*` — with an
    /// optional iteration of a body that can match nothing given a second way
    /// in, its states before reading written again, and a failure state.
    #[test]
    fn each_construct_writes_the_states_it_is_documented_to() {
        for (pattern, states) in [
            ("", 1),
            ("a", 2),
            ("abc", 4),
            (".", 2),
            ("[a-z]", 2),
            ("\\d\\W", 3),
            ("^a$", 4),
            ("\\b\\B", 3),
            ("a|b", 4),
            ("a|b|c", 6),
            ("a|", 3),
            ("(a)", 2),
            ("(?:)", 1),
            ("()*", 1),
            ("a{0}", 1),
            ("a*", 3),
            ("a*?", 3),
            ("a+", 4),
            ("a?", 3),
            ("a??", 3),
            ("a{3}", 4),
            ("a{2,}", 5),
            ("a{1,3}", 6),
            ("(?:ab)*", 4),
            // An optional copy of a body that can match nothing: the body,
            // the failure state, the body's split again — its `a` is not
            // written twice — and the copy's split.
            ("(?:a?){0,1}", 6),
            // Two such copies share the failure state.
            ("(?:a?){0,2}", 10),
            // A loop over such a body: its split, the body, the failure state
            // and the body's split again.
            ("(?:a?)*", 6),
            // A loop that always consumes needs no second way in.
            ("(?:ab?)*", 5),
        ] {
            assert_eq!(program(pattern).len(), states, "{pattern:?}");
        }
    }

    /// The program's classes are each read once, however many states read
    /// them, and a class written twice the same way is one class.
    #[test]
    fn a_class_is_read_once() {
        let repeated = program("\\w{50}[a-c][abc]\\w");
        assert_eq!(repeated.classes.len(), 2);
        assert_eq!(repeated.len(), 54);
    }

    /// **The class tables were compiled from the vendored UCD**, a few
    /// members each way: a digit of another script, a letter number that is
    /// no digit, the separators `White_Space` names and one it does not, and
    /// each part of the word class — a letter from a `First>`–`Last>` range,
    /// a mark, a connector, a joiner, a letter number and a symbol that is
    /// `Other_Alphabetic`.
    #[test]
    fn the_class_tables_were_compiled_from_the_file() {
        let class = |shorthand| Class::of(false, &[ClassMember::Shorthand(shorthand)], Fold::Exact);
        let digit = class(Shorthand::Digit);
        let space = class(Shorthand::Space);
        let word = class(Shorthand::Word);
        for c in ['0', '9', '\u{663}', '\u{FF15}', '\u{1D7CE}'] {
            assert!(digit.contains(c), "{c:?} is Nd");
        }
        for c in ['a', '\u{B2}', '\u{2160}', '\u{BD}', '-'] {
            assert!(!digit.contains(c), "{c:?} is no Nd");
        }
        for c in [
            ' ', '\t', '\n', '\u{B}', '\u{C}', '\r', '\u{85}', '\u{A0}', '\u{2003}', '\u{2028}',
            '\u{3000}',
        ] {
            assert!(space.contains(c), "{c:?} is White_Space");
        }
        for c in ['\u{200B}', '\u{FEFF}', 'a', '\u{180E}'] {
            assert!(!space.contains(c), "{c:?} is no White_Space");
        }
        for c in [
            'a',
            'Z',
            '\u{E9}',
            '\u{3B1}',
            '\u{5D0}',
            '\u{4E00}',
            '\u{9FFF}',
            '\u{AC00}',
            '\u{20000}',
            '\u{301}',
            '\u{903}',
            '\u{20DD}',
            '_',
            '\u{203F}',
            '\u{200C}',
            '\u{200D}',
            '\u{2160}',
            '\u{24B6}',
            '\u{345}',
            '7',
            '\u{663}',
        ] {
            assert!(word.contains(c), "{c:?} is a word character");
        }
        for c in [
            ' ',
            '-',
            '.',
            '\u{2014}',
            '\u{B2}',
            '$',
            '\u{1F600}',
            '\u{E000}',
        ] {
            assert!(!word.contains(c), "{c:?} is no word character");
        }
        // The complements are the complements, and a negated class is the
        // complement of what it names.
        let not_word = class(Shorthand::NotWord);
        let negated = Class::of(
            true,
            &[ClassMember::Shorthand(Shorthand::Word)],
            Fold::Exact,
        );
        for c in ['a', ' ', '\u{301}', '-', '\u{4E00}'] {
            assert_eq!(not_word.contains(c), !word.contains(c), "{c:?}");
            assert_eq!(negated.contains(c), !word.contains(c), "{c:?}");
        }
        let both = Class::of(
            false,
            &[
                ClassMember::Shorthand(Shorthand::Digit),
                ClassMember::Shorthand(Shorthand::NotDigit),
            ],
            Fold::Exact,
        );
        assert!(['a', '0', ' ', '\u{10FFFF}']
            .iter()
            .all(|&c| both.contains(c)));
    }

    /// Every table is sorted, its ranges disjoint and apart, so a bisection
    /// over it is a lookup.
    #[test]
    fn the_tables_are_sorted_and_merged() {
        for table in [PATTERN_DIGIT, PATTERN_SPACE, PATTERN_WORD] {
            assert!(!table.is_empty());
            for pair in table.windows(2) {
                let [(first, last), (next, _)] = pair else {
                    continue;
                };
                assert!(first <= last && last + 1 < *next, "{pair:?}");
            }
        }
        assert_eq!(
            merged(vec![(5, 9), (1, 2), (3, 4), (8, 12), (20, 20)]),
            vec![(1, 12), (20, 20)]
        );
    }

    /// Which states reach the match without reading, each way a position can
    /// stand: `a|b?` reaches it from its optional copy's split and its root
    /// split however a position stands; `\b$` only at the end of a line on a
    /// boundary, and `^` only at its start.
    #[test]
    fn the_states_that_end_without_reading_are_found_for_each_way() {
        let reach = |pattern: &str, way: Way| -> Vec<u32> {
            let program = program(pattern);
            (0..u32::try_from(program.len()).unwrap_or(0))
                .filter(|&state| program.ends_from(state, way))
                .collect()
        };
        // 0 match, 1 `a`, 2 `b`, 3 the optional copy's split, 4 the root's.
        for way in 0..8 {
            assert_eq!(reach("a|b?", Way(way)), [0, 3, 4], "way {way}");
        }
        // 0 match, 1 `$`, 2 `\b`.
        assert_eq!(reach("\\b$", Way::of(false, true, true)), [0, 1, 2]);
        assert_eq!(reach("\\b$", Way::of(false, true, false)), [0, 1]);
        assert_eq!(reach("\\b$", Way::of(false, false, true)), [0]);
        assert_eq!(reach("^", Way::of(true, false, false)), [0, 1]);
        assert_eq!(reach("^", Way::of(false, true, true)), [0]);
    }

    /// A program at the cap is written, and one a state past it is none: the
    /// writer stops at the cap.
    #[test]
    fn a_program_past_the_cap_is_none() {
        let at_cap = Syntax::Repeat {
            inner: Box::new(Syntax::Char('a')),
            min: 8_191,
            max: Some(8_191),
            greedy: true,
        };
        assert_eq!(
            compile(&at_cap, Fold::Exact).map(|p| p.len()),
            Some(MAX_PATTERN_STATES)
        );
        let past = Syntax::Repeat {
            inner: Box::new(Syntax::Char('a')),
            min: 8_192,
            max: Some(8_192),
            greedy: true,
        };
        assert!(compile(&past, Fold::Exact).is_none());
    }
}
