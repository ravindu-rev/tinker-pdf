//! The simulation: a program run in lockstep over a line's characters
//! (`docs/design/regex-search.md`, "The simulation" and "Every hit of a line
//! in one pass").
//!
//! A line's positions are the boundaries of its characters, from 0 to its
//! length. At each one the simulation keeps the threads waiting to read the
//! next character, each a state, the position its match began at and the
//! search it belongs to, in priority order: every thread of an earlier search
//! above every thread of a later one, and within a search the order a
//! backtracking reading would try them in. Reading a character moves each
//! thread that reads it on, and follows every state taken without reading —
//! splits, assertions, the match — at the position after it, a split's first
//! way before its second. A state entered at a position is not entered there
//! again, by any thread of any search, so a line of `n` characters enters at
//! most the program's states times `n + 1`, which is what is counted.
//!
//! A state that reads a character may go on two ways from it, where the
//! character both begins a longer image of a class and is an image of it on
//! its own (`docs/design/regex-search.md`, "Folding a pattern"): the longer
//! image first, as a split's first way. Whole word is the pattern between two
//! `\b`s: a search starts a thread only at one of the line's word boundaries
//! and takes the match state only at one, which adds no state.

use core::ops::Range;
use std::collections::VecDeque;

use super::compile::{Program, State, Way};
use super::Assertion;

/// What a run over a line found and did.
pub(super) struct Outcome {
    /// Its hits, in order.
    pub(super) hits: Vec<Range<usize>>,
    /// The states it entered.
    pub(super) entered: u64,
    /// The word boundaries its cursor moved past.
    pub(super) steps: u64,
}

/// Runs `program` over `line`, whose word boundaries are `boundaries` — read
/// where the program asserts `\b` or `\B` or `whole_word` asks for them, and
/// may be empty otherwise — a hit only between two of them where
/// `whole_word`.
pub(super) fn run(
    program: &Program,
    line: &str,
    boundaries: &[usize],
    whole_word: bool,
) -> Outcome {
    let states = program.len();
    let mut at_line = Line {
        length: line.len(),
        boundaries,
        cursor: 0,
        steps: 0,
    };
    let mut run = Run {
        program,
        stack: Vec::new(),
        entered: 0,
        whole_word,
    };
    // The characters read before the one being read, as many as a state may
    // look back at, the last last.
    let mut before: Vec<char> = Vec::with_capacity(program.reach);
    let mut current = Position::new(states);
    let mut next = Position::new(states);
    let mut searches = Searches::new();
    let mut hits = Vec::new();
    let mut at = 0usize;
    let mut chars = line.chars();
    loop {
        let here = at_line.at(at);
        let after = chars.clone().next().map(|c| at + c.len_utf8());
        // Until a search records a match, a new start joins it at each
        // position, below all its others; only the last search can be one.
        // Under whole word, only at a word boundary.
        let may_start = !whole_word || here.holds(Assertion::WordBoundary);
        if let Some(search) = searches.starting(at).filter(|_| may_start) {
            let thread = Thread {
                state: program.start,
                start: at,
                search,
            };
            if run.follow(thread, here, &mut current) {
                searches.record(search, at..at, after);
            }
        }
        searches.hand_out(&current.threads, &mut hits);
        let Some(c) = chars.next() else {
            break;
        };
        let to = at + c.len_utf8();
        let there = at_line.at(to);
        next.clear();
        'threads: for thread in &current.threads {
            for state in program.read(thread.state, c, &before).into_iter().flatten() {
                let moved = Thread { state, ..*thread };
                if run.follow(moved, there, &mut next) {
                    // Leftmost-first discards every thread below the one
                    // that matched: its own search's and every later
                    // search's.
                    searches.record(thread.search, thread.start..to, None);
                    break 'threads;
                }
            }
        }
        if program.reach > 0 {
            if before.len() == program.reach {
                before.remove(0);
            }
            before.push(c);
        }
        core::mem::swap(&mut current, &mut next);
        at = to;
    }
    // At the line's end every thread has nothing left to read, so every
    // search's match is final.
    searches.finish(&mut hits);
    Outcome {
        hits,
        entered: run.entered,
        steps: at_line.steps,
    }
}

/// The line being read: its length, and its word boundaries where they are
/// read, by a cursor that only moves forward.
struct Line<'b> {
    length: usize,
    boundaries: &'b [usize],
    cursor: usize,
    /// The boundaries the cursor moved past.
    steps: u64,
}

impl Line<'_> {
    /// How the assertions stand at byte `at`; asked of positions in order.
    fn at(&mut self, at: usize) -> Way {
        while self.boundaries.get(self.cursor).is_some_and(|&b| b < at) {
            self.cursor += 1;
            self.steps += 1;
        }
        Way::of(
            at == 0,
            at == self.length,
            self.boundaries.get(self.cursor) == Some(&at),
        )
    }
}

/// One thread: a state that waits to read a character, the byte its match
/// began at, and the search it belongs to.
#[derive(Clone, Copy)]
struct Thread {
    state: u32,
    start: usize,
    search: usize,
}

/// One position: the states entered there, as a sparse set the size of the
/// program with the search that entered each, and the threads waiting there,
/// in priority order.
struct Position {
    dense: Vec<(u32, usize)>,
    sparse: Vec<u32>,
    threads: Vec<Thread>,
}

impl Position {
    fn new(states: usize) -> Position {
        Position {
            dense: Vec::with_capacity(states),
            sparse: vec![0; states],
            threads: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.dense.clear();
        self.threads.clear();
    }

    /// Enters `state` here for `search`, or names the search that entered it
    /// here already — `search` itself for a state the program does not hold.
    fn enter(&mut self, state: u32, search: usize) -> Result<(), usize> {
        let Some(slot) = self.sparse.get_mut(state as usize) else {
            return Err(search);
        };
        if let Some(&(entered, by)) = self.dense.get(*slot as usize) {
            if entered == state {
                return Err(by);
            }
        }
        // The set holds at most one entry a state, and the program's states
        // are fewer than `u32::MAX`.
        *slot = u32::try_from(self.dense.len()).unwrap_or(u32::MAX);
        self.dense.push((state, search));
        Ok(())
    }
}

/// What a run shares between its positions: the program, the stack its
/// following uses, the count of states entered, and whether the match state
/// is taken only at a word boundary.
struct Run<'p> {
    program: &'p Program,
    stack: Vec<u32>,
    entered: u64,
    whole_word: bool,
}

impl Run<'_> {
    /// Enters `thread`'s state at the position `here` describes and every
    /// state taken from it without reading, a split's first way before its
    /// second, into `into`; a state that reads a character waits there.
    /// Whether the match state was reached: then nothing below it is
    /// followed, and nothing below it enters a state at the position.
    ///
    /// A thread that comes to a state entered at the position already is
    /// dropped, and loses nothing: the thread there goes on as it would, and
    /// is above it. But for the one place where an earlier search's state
    /// does not stand for what a later one would do there: where a match
    /// ends, a state the earlier search entered from which the match state is
    /// reached without reading leads the search that match begins to an empty
    /// match there, which is that search's own and not the earlier one's. So
    /// a thread that comes to a state another search entered at the position,
    /// from which the match state is reached there without reading, records
    /// its own search's match — an empty one, since only the start of the
    /// search a match ending there began can come to one: before a match, no
    /// thread enters such a state without reaching the match state itself —
    /// and nothing is entered or counted twice.
    ///
    /// Under whole word the match state is taken only at a word boundary, and
    /// is reached from nowhere elsewhere.
    fn follow(&mut self, thread: Thread, way: Way, into: &mut Position) -> bool {
        self.stack.clear();
        self.stack.push(thread.state);
        let matches_here = !self.whole_word || way.holds(Assertion::WordBoundary);
        while let Some(state) = self.stack.pop() {
            if let Err(by) = into.enter(state, thread.search) {
                if by != thread.search && matches_here && self.program.ends_from(state, way) {
                    self.stack.clear();
                    return true;
                }
                continue;
            }
            self.entered += 1;
            match self.program.states.get(state as usize) {
                Some(
                    State::Char { .. }
                    | State::Any { .. }
                    | State::Class { .. }
                    | State::Tail { .. },
                ) => {
                    into.threads.push(Thread { state, ..thread });
                }
                Some(State::Split { first, second }) => {
                    self.stack.push(*second);
                    self.stack.push(*first);
                }
                Some(State::Assert { assertion, next }) => {
                    if way.holds(*assertion) {
                        self.stack.push(*next);
                    }
                }
                Some(State::Match) => {
                    if matches_here {
                        self.stack.clear();
                        return true;
                    }
                }
                Some(State::Fail) | None => {}
            }
        }
        false
    }
}

/// One search: where it starts, and the match it has recorded so far.
struct Search {
    start: usize,
    matched: Option<Range<usize>>,
}

/// The searches running, in order, each named by its place in the line's
/// sequence of searches: `first` is the name of the front one, and the rest
/// follow it, one each.
struct Searches {
    first: usize,
    queue: VecDeque<Search>,
}

impl Searches {
    fn new() -> Searches {
        Searches {
            first: 0,
            queue: VecDeque::from([Search {
                start: 0,
                matched: None,
            }]),
        }
    }

    /// The last search, where it has recorded no match and starts at or
    /// before `at`: the one a start thread joins there.
    fn starting(&self, at: usize) -> Option<usize> {
        let last = self.queue.back()?;
        (last.matched.is_none() && last.start <= at).then(|| self.first + self.queue.len() - 1)
    }

    /// Search `search` recorded `matched`: a first match, or one replacing an
    /// earlier match of its own, which discards every search behind it. The
    /// search after it starts where the match ends — at `after`, a character
    /// further, for an empty one, or nowhere where the line has ended.
    fn record(&mut self, search: usize, matched: Range<usize>, after: Option<usize>) {
        let Some(index) = search.checked_sub(self.first) else {
            return;
        };
        let Some(slot) = self.queue.get_mut(index) else {
            return;
        };
        let start = if matched.is_empty() {
            after
        } else {
            Some(matched.end)
        };
        slot.matched = Some(matched);
        self.queue.truncate(index + 1);
        if let Some(start) = start {
            self.queue.push_back(Search {
                start,
                matched: None,
            });
        }
    }

    /// Hands out, in order, each search at the front whose match is final —
    /// it has one and no thread of it is left — a match that covers no
    /// character being no hit.
    fn hand_out(&mut self, threads: &[Thread], hits: &mut Vec<Range<usize>>) {
        while let Some(front) = self.queue.front() {
            let Some(matched) = &front.matched else {
                return;
            };
            // Threads are in the order of their searches, so the front's
            // are first where it has any.
            if threads.first().is_some_and(|t| t.search == self.first) {
                return;
            }
            if !matched.is_empty() {
                hits.push(matched.clone());
            }
            self.queue.pop_front();
            self.first += 1;
        }
    }

    /// Hands out every match recorded, the line having ended.
    fn finish(self, hits: &mut Vec<Range<usize>>) {
        hits.extend(
            self.queue
                .into_iter()
                .filter_map(|search| search.matched)
                .filter(|matched| !matched.is_empty()),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::regex::SearchPattern;

    fn hits(pattern: &str, line: &str) -> Vec<(usize, usize)> {
        SearchPattern::parse(pattern)
            .unwrap_or_else(|error| panic!("{pattern:?}: {error}"))
            .matches(line)
            .into_iter()
            .map(|hit| (hit.start, hit.end))
            .collect()
    }

    /// A later search runs behind an earlier one that is still alive, and
    /// its hits wait for it: `x*y|x` over `xxx` is three hits, held until the
    /// first search, hoping for a `y`, dies at the line's end; and with a `y`
    /// at the end the first search's match replaces its first and discards
    /// every search behind it.
    #[test]
    fn a_search_behind_a_live_one_waits_and_is_discarded_with_its_match() {
        assert_eq!(hits("x*y|x", "xxx"), [(0, 1), (1, 2), (2, 3)]);
        assert_eq!(hits("x*y|x", "xxxy"), [(0, 4)]);
        assert_eq!(hits("x*y|x", "xxxyx"), [(0, 4), (4, 5)]);
    }

    /// An empty match is no hit and moves the next search a character on,
    /// a multi-byte one by its bytes; at the line's end there is none.
    #[test]
    fn an_empty_match_moves_the_next_search_a_character_on() {
        assert_eq!(hits("a*", "bab"), [(1, 2)]);
        assert_eq!(hits("é*", "xéé"), [(1, 5)]);
        assert_eq!(hits("é?", "é"), [(0, 2)]);
        assert!(hits("", "abc").is_empty());
        assert!(hits("x*", "").is_empty());
    }

    /// Where a match ends, the search it begins has an empty match of its
    /// own through a state the match passed there — a lazy optional's way
    /// past its body, a lazy loop's way out — and records it: no hit, and
    /// the search after it starts a character on, never reading on into a
    /// longer match the search run alone would not prefer.
    #[test]
    fn the_search_a_match_begins_finds_its_empty_match_where_the_match_ended() {
        assert_eq!(hits("\\w|[\\w-]??", "a-"), [(0, 1)]);
        assert_eq!(hits("(?:[ab]?)+?|\u{E9}", "a\u{E9}"), [(0, 1)]);
        assert_eq!(hits("a|", "aa"), [(0, 1), (1, 2)]);
    }

    /// The count is every state entered, never more than the program's
    /// states at each position, and counting changes no hit.
    #[test]
    fn the_count_is_the_states_entered() {
        let pattern = SearchPattern::parse("ab|ac").expect("parses");
        let (counted, stats) = pattern.matches_counted("xac");
        assert_eq!(counted, pattern.matches("xac"));
        assert!(
            matches!(counted.as_slice(), [hit] if *hit == (1..3)),
            "{counted:?}"
        );
        // At 0 and at 1 a start enters the split and both `a`s; at 2 the `a`
        // read at 1 goes on into `b` and `c`, and a start enters the three
        // again; at 3 the `c` reads on into the match, which cuts the threads
        // below it, and the search behind it starts there.
        assert_eq!(stats.pattern_states_entered, 3 + 3 + (2 + 3) + (1 + 3));
        assert!(stats.pattern_states_entered <= (pattern.states() * 4) as u64);
    }
}
