//! Which paragraphs are the items of lists, and what each list holds.
//!
//! A mark says little by itself: a paragraph may open with a year, with an initial
//! or, where people talk, with a dash. What it stands among says the rest. A
//! **bullet** opens an item wherever it is drawn. A **number** does where the next of
//! its list or the one before it stands where it does ([`pair`]), and a **dash**, or
//! another character that text has too, beside a second or before rows that hang
//! under its text.
//!
//! The paragraphs are taken in the order they are read ([`read`]). One that opens
//! with a mark goes on with the list that has its last where it is, opens one in the
//! item it stands an em further in than, and starts another otherwise. One with no
//! mark is of the item whose text starts no further in than it does, and ends the
//! list where there is none. An image or a table is the last item's where the list
//! goes on after it.

use std::collections::BTreeMap;

use super::paragraphs::{Measure, NEAR};
use super::{body, Mark, MarkKind, Numbering, Setting};
use crate::reading_order::COLUMN_MIN_WIDTH_EMS;

/// How many lists are open one in another at most; what is set in further is of the
/// innermost.
pub(super) const MAX_DEPTH: usize = 12;

/// How far further in than the mark of an item the marks of a list in it start, as a
/// share of the size.
const NESTED: f64 = 1.0;

/// Whether `mark` stands where one does whose own start and whose text's are `place`,
/// `shift` further along: numbers are set to start at one place, or to end there.
fn stands_at(mark: &Mark, place: (f64, f64), shift: f64, size: f64) -> bool {
    let near = |a: f64, b: f64| (b - a - shift).abs() <= NEAR * size;
    near(place.0, mark.from) || near(place.1, mark.text)
}

/// Finds the numbers that `rows`, a document's in the order they are read, open
/// with where the one before or the one after does, in rows set alike
/// ([`Mark::paired`]).
pub(super) fn pair(rows: &mut [Setting], measure: &Measure) {
    // The last rows that open with each number, one for each place it stands at.
    let mut last: BTreeMap<(MarkKind, Numbering, i32), Vec<usize>> = BTreeMap::new();
    let mut paired: Vec<usize> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let Some(mark) = &row.mark else { continue };
        let stands = |other: &usize| {
            let other = rows.get(*other);
            let own = other.and_then(|other| Some((other, other.mark.as_ref()?)));
            own.is_some_and(|(other, own)| {
                let turned = measure.turned(other.flow, row.flow);
                let place = (own.from, own.text);
                let mut shifts = [0.0, turned].into_iter();
                shifts.any(|shift| stands_at(mark, place, shift, row.size))
            })
        };
        let alike = |other: &usize| {
            let other = rows.get(*other).map(|other| &other.letters);
            other.is_some_and(|other| other.are_set_as(&row.letters))
        };
        for (numbering, number) in mark.numbers() {
            let before = last.get(&(mark.kind, numbering, number - 1));
            let before = before.into_iter().flatten();
            for other in before.filter(|other| stands(other) && alike(other)) {
                paired.extend([*other, at]);
            }
            let held = last.entry((mark.kind, numbering, number)).or_default();
            held.retain(|other| !stands(other));
            held.push(at);
            if held.len() > MAX_DEPTH {
                held.remove(0);
            }
        }
    }
    for at in paired {
        if let Some(mark) = rows.get_mut(at).and_then(|row| row.mark.as_mut()) {
            mark.paired = true;
        }
    }
}

/// A part of a document's text, or what stands in it, as a list may hold it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Leaf<'a> {
    /// A paragraph.
    Text {
        /// Its first row.
        first: &'a Setting,
        /// Where the row of it that starts first does.
        from: f64,
        /// Whether those under its first hang under the text after its mark.
        hangs: bool,
    },
    /// A heading, which no list holds.
    Heading,
    /// An image or a table.
    Object,
}

/// A part of a document's text with its lists put together, each leaf by its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Leaf(usize),
    /// A list: of each item the paragraph that opens with its mark, and what it
    /// holds after that.
    List(Vec<(usize, Vec<Node>)>),
}

/// `leaves`, which are read one after another, with their lists put together.
pub(crate) fn read(leaves: &[Leaf<'_>], measure: &Measure) -> Vec<Node> {
    let mut lists = Lists {
        measure,
        out: Vec::new(),
        open: Vec::new(),
        held: Vec::new(),
        flow: 0,
        text: None,
    };
    for (at, leaf) in leaves.iter().enumerate() {
        match leaf {
            Leaf::Heading => {
                lists.end(0);
                lists.out.push(Node::Leaf(at));
            }
            Leaf::Object if lists.open.is_empty() => lists.out.push(Node::Leaf(at)),
            Leaf::Object => lists.held.push(at),
            Leaf::Text { first, from, hangs } => {
                let mark = first.mark.as_ref();
                match mark.filter(|mark| *hangs || !measure.is_first_of_talk(first, mark)) {
                    Some(mark) => lists.item(at, first, mark, *hangs),
                    None => lists.paragraph(at, first, *from),
                }
            }
        }
    }
    lists.end(0);
    lists.out
}

struct Lists<'a> {
    measure: &'a Measure,
    out: Vec<Node>,
    /// The lists that are open, each in the last item of the one before it.
    open: Vec<Level>,
    /// What was read after the last item and is of it where the list goes on.
    held: Vec<usize>,
    /// The flow the places of the open lists are in.
    flow: usize,
    /// The flow of the last paragraph in no list, and where that starts.
    text: Option<(usize, f64)>,
}

/// A list that is open.
struct Level {
    kind: MarkKind,
    label: String,
    /// Where the mark of its last item starts, and where the text of that does.
    place: (f64, f64),
    /// The number of its last item, in each way its numbers may be read.
    numbers: Vec<(Numbering, i32)>,
    items: Vec<(usize, Vec<Node>)>,
    /// Whether what it is made of says that it is a list, however short.
    sure: bool,
    /// Whether it opened where the item it is in did.
    flush: bool,
    /// How many of the last nodes of its last item are such lists, which are that
    /// item's only where another comes after it.
    after: usize,
}

impl Lists<'_> {
    /// How much further along than in the flow `from` what stands at a place of one
    /// is in `to`: nothing where the two are one column of two pages, and as much as
    /// the columns are apart where they are not.
    fn shift(&self, from: usize, to: usize, size: f64) -> f64 {
        let turned = self.measure.turned(from, to);
        if turned.abs() < COLUMN_MIN_WIDTH_EMS * size {
            0.0
        } else {
            turned
        }
    }

    /// Takes the paragraph `at`, which opens with `mark`.
    fn item(&mut self, at: usize, first: &Setting, mark: &Mark, hangs: bool) {
        let size = first.size;
        let near = self.shift(self.flow, first.flow, size);
        // The innermost list it goes on with, where that is on this page.
        let goes_on = |shift: f64| {
            let goes = |level: &Level| level.goes_on(mark, shift, size);
            Some((self.open.iter().rposition(goes)?, shift))
        };
        let turned = self.measure.turned(self.flow, first.flow);
        let found = goes_on(near).or_else(|| goes_on(turned));
        let shift = found.map_or(near, |(_, shift)| shift);
        for level in &mut self.open {
            level.place = (level.place.0 + shift, level.place.1 + shift);
        }
        self.flow = first.flow;
        if let Some((level, _)) = found {
            self.settle();
            self.end(level + 1);
            if let Some(level) = self.open.last_mut() {
                level.take(at, mark, hangs);
            }
            return;
        }
        // The lists it stands further in than, and one of another kind that it opens
        // just where an item of does.
        let further = |level: &Level| mark.from - level.place.0;
        let within = |level: &Level| further(level) >= NESTED * size;
        let depth = self.open.iter().rposition(within);
        let depth = depth.map_or(0, |level| level + 1);
        let flush = self.open.get(depth).is_some_and(|level| {
            level.kind != mark.kind && mark.opens() && further(level).abs() <= NEAR * size
        });
        let depth = (depth + usize::from(flush)).min(MAX_DEPTH);
        if depth > 0 {
            self.settle();
        }
        self.end(depth);
        self.open.push(Level {
            kind: mark.kind,
            label: mark.label.clone(),
            place: (mark.from, mark.text),
            numbers: mark.numbers().collect(),
            items: vec![(at, Vec::new())],
            sure: mark.aside || mark.kind == MarkKind::Bullet || !mark.kind.is_number() && hangs,
            flush,
            after: 0,
        });
    }

    /// Takes the paragraph `at`, which opens with no mark and starts at `from`.
    fn paragraph(&mut self, at: usize, first: &Setting, from: f64) {
        let near = NEAR * first.size;
        let shift = self.shift(self.flow, first.flow, first.size);
        let reaches = |level: &Level| from >= level.place.1 + shift - near;
        // One that starts where those in no list do is none of an item's, where the
        // marks hang in the margin and the text of the items is set as the rest is.
        let text = self
            .text
            .map(|(flow, from)| from + self.shift(flow, first.flow, first.size));
        let hung = |level: &Level| text.is_some_and(|text| text >= level.place.1 + shift - near);
        let held = !self.open.first().is_some_and(hung);
        match self.open.iter().rposition(reaches).filter(|_| held) {
            Some(level) => {
                self.settle();
                self.end(level + 1);
                if let Some(level) = self.open.last_mut() {
                    level.hold([Node::Leaf(at)], false);
                }
            }
            None => {
                self.end(0);
                self.out.push(Node::Leaf(at));
                self.text = Some((first.flow, from));
            }
        }
    }

    /// Gives the last item what was read after it, for its list goes on.
    fn settle(&mut self) {
        let held = std::mem::take(&mut self.held);
        if let Some(level) = self.open.last_mut() {
            level.hold(held.into_iter().map(Node::Leaf), false);
        }
    }

    /// Ends the lists that are open past the first `depth`, and what was read after
    /// them is after them where none is left.
    fn end(&mut self, depth: usize) {
        while self.open.len() > depth {
            let Some(level) = self.open.pop() else { break };
            let flush = level.flush;
            let nodes = level.end();
            match self.open.last_mut() {
                Some(level) => level.hold(nodes, flush),
                None => self.out.extend(nodes),
            }
        }
        if depth == 0 {
            let held = std::mem::take(&mut self.held);
            self.out.extend(held.into_iter().map(Node::Leaf));
        }
    }
}

impl Mark {
    /// The number it is, in each way it may be read as one.
    fn numbers(&self) -> impl Iterator<Item = (Numbering, i32)> + '_ {
        let all = Numbering::ALL.into_iter().filter(|_| self.kind.is_number());
        all.filter_map(|numbering| Some((numbering, numbering.read(body(&self.label))?)))
    }

    /// Whether a list opens with it: any but a number that is not the first.
    fn opens(&self) -> bool {
        !self.kind.is_number() || self.numbers().any(|(_, number)| number == 1)
    }

    /// Whether `next` is the number after it.
    pub(super) fn is_before(&self, next: &Mark) -> bool {
        let follows = |(numbering, number): (Numbering, i32)| {
            next.numbers().any(|next| next == (numbering, number + 1))
        };
        self.kind == next.kind && self.numbers().any(follows)
    }
}

impl Level {
    /// The number `mark` is, in each way that goes on from the last item's: the one
    /// after it, or else a later one, where the list has two or its marks are sure.
    fn next(&self, mark: &Mark) -> Vec<(Numbering, i32)> {
        let read = |later: bool| {
            let numbers = mark.numbers().filter(move |(numbering, number)| {
                self.numbers.iter().any(|(held, last)| {
                    held == numbering && (*number == last + 1 || later && number > last)
                })
            });
            numbers.collect::<Vec<_>>()
        };
        let next = read(false);
        if next.is_empty() && (mark.aside || self.items.len() > 1) {
            return read(true);
        }
        next
    }

    /// Whether `mark`, set at `size`, is that of its next item: the same bullet, or a
    /// number that goes on from its last, where that has its own.
    fn goes_on(&self, mark: &Mark, shift: f64, size: f64) -> bool {
        self.kind == mark.kind
            && stands_at(mark, self.place, shift, size)
            && if mark.kind.is_number() {
                !self.next(mark).is_empty()
            } else {
                self.label == mark.label
            }
    }

    /// Takes the paragraph `at`, which opens with `mark`, as its next item.
    fn take(&mut self, at: usize, mark: &Mark, hangs: bool) {
        self.numbers = self.next(mark);
        self.place = (mark.from, mark.text);
        self.items.push((at, Vec::new()));
        self.sure |= hangs || self.items.len() > 1;
        self.after = 0;
    }

    /// Takes `nodes` as the last of its last item's: lists that opened where that did
    /// (`flush`), or anything else.
    fn hold(&mut self, nodes: impl IntoIterator<Item = Node>, flush: bool) {
        let Some((_, held)) = self.items.last_mut() else {
            return;
        };
        let before = held.len();
        held.extend(nodes);
        let more = held.len() - before;
        if more > 0 {
            self.after = if flush { self.after + more } else { 0 };
        }
    }

    /// It as a list, with what is after it and in none of its items; or, where a
    /// number or a dash alone does not make one, as the paragraphs it is.
    fn end(mut self) -> Vec<Node> {
        let mut after = Vec::new();
        if let Some((_, held)) = self.items.last_mut() {
            after = held.split_off(held.len() - self.after.min(held.len()));
        }
        let mut out = Vec::new();
        if self.sure {
            out.push(Node::List(self.items));
        } else {
            for (first, held) in self.items {
                out.push(Node::Leaf(first));
                out.extend(held);
            }
        }
        out.extend(after);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lists of paragraphs of one row each, by how far in it starts and what it
    /// says: `0` and on for a paragraph, and an item in brackets with what it holds.
    fn lists(rows: &[(f64, &str)]) -> String {
        fn put(nodes: &[Node], out: &mut String) {
            for node in nodes {
                match node {
                    Node::Leaf(at) => *out += &format!("{at} "),
                    Node::List(items) => {
                        for (first, held) in items {
                            *out += &format!("[{first} ");
                            put(held, out);
                            *out = format!("{}] ", out.trim_end());
                        }
                    }
                }
            }
        }
        let rows = rows.iter().enumerate();
        let mut rows: Vec<Setting> = rows
            .map(|(at, (from, text))| Setting::row(at, *from, text))
            .collect();
        let whole = 0..rows.len();
        let whole = std::slice::from_ref(&whole);
        let measure = Measure::of(&mut rows, whole, None, &BTreeMap::new());
        let leaves = rows.iter().map(|first| match first.last {
            Some('#') => Leaf::Heading,
            Some('@') => Leaf::Object,
            _ => Leaf::Text {
                first,
                from: first.from,
                hangs: false,
            },
        });
        let mut out = String::new();
        put(&read(&leaves.collect::<Vec<_>>(), &measure), &mut out);
        out.trim_end().to_string()
    }

    #[test]
    fn a_list_holds_the_items_that_go_on_with_it() {
        let rows = [
            (0.0, "1. one"),
            (0.0, "2. two"),
            (0.0, "3. three"),
            (0.0, "text"),
        ];
        assert_eq!(lists(&rows), "[0] [1] [2] 3");
        // The next of its numbers at its place, and once it has two a later one.
        let rows = [
            (0.0, "a) one"),
            (0.0, "b) two"),
            (0.0, "e) five"),
            (0.0, "1) another"),
        ];
        assert_eq!(lists(&rows), "[0] [1] [2] 3");
        // Another bullet, or the same at another place, is another list's.
        let rows = [
            (0.0, "\u{2022} one"),
            (0.0, "\u{25aa} two"),
            (0.0, "\u{25aa} three"),
        ];
        assert_eq!(lists(&rows), "[0] [1] [2]");
        let rows = [
            (0.0, "\u{2022} one"),
            (12.0, "\u{2022} in it"),
            (0.0, "\u{2022} two"),
        ];
        assert_eq!(lists(&rows), "[0 [1]] [2]");
    }

    #[test]
    fn a_number_or_a_dash_alone_is_no_list() {
        for alone in ["1. one", "1984. A year", "- a dash", "A. Name"] {
            assert_eq!(lists(&[(0.0, alone), (0.0, "text")]), "0 1", "{alone}");
        }
        assert_eq!(lists(&[(0.0, "\u{2022} a bullet"), (0.0, "text")]), "[0] 1");
        assert_eq!(lists(&[(0.0, "- one"), (0.0, "- two")]), "[0] [1]");
        assert_eq!(lists(&[(0.0, "1. one"), (0.0, "3. three")]), "0 1");
        // One is no number of the other's list, nor in one.
        assert_eq!(
            lists(&[(0.0, "2. two"), (0.0, "1. one"), (0.0, "2. two")]),
            "0 [1] [2]"
        );
    }

    #[test]
    fn a_list_is_in_twelve_others_at_most() {
        let marks = ["\u{2022} one", "\u{25aa} one"];
        let rows = (0..40).map(|at| (12.0 * f64::from(at), marks[at as usize % 2]));
        let read = lists(&rows.collect::<Vec<_>>());
        let deep = |(depth, most): (usize, usize), c: char| match c {
            '[' => (depth + 1, most.max(depth + 1)),
            ']' => (depth - 1, most),
            _ => (depth, most),
        };
        assert_eq!(
            read.chars().fold((0, 0), deep),
            (0, MAX_DEPTH + 1),
            "{read}"
        );
        assert_eq!(read.matches('[').count(), 40);
    }

    #[test]
    fn an_item_holds_what_is_set_under_its_text() {
        let rows = [
            (0.0, "1. one"),
            (18.0, "of the first"),
            (18.0, "(a) in it"),
            (18.0, "(b) and"),
            (42.0, "of the second in it"),
            (18.0, "of the first again"),
            (0.0, "2. two"),
            (6.0, "text"),
        ];
        assert_eq!(lists(&rows), "[0 1 [2] [3 4] 5] [6] 7");
        // An image is the last one's where the list goes on, and a heading ends it.
        let rows = [
            (0.0, "1. one"),
            (0.0, "image @"),
            (0.0, "2. two"),
            (0.0, "image @"),
            (0.0, "text"),
        ];
        assert_eq!(lists(&rows), "[0 1] [2] 3 4");
        let rows = [
            (0.0, "\u{2022} one"),
            (0.0, "Heading #"),
            (0.0, "\u{2022} two"),
        ];
        assert_eq!(lists(&rows), "[0] 1 [2]");
        // A list that opens just where an item does is in it where another follows.
        let rows = [
            (0.0, "1. one"),
            (0.0, "\u{2022} in it"),
            (0.0, "2. two"),
            (0.0, "\u{2022} after"),
        ];
        assert_eq!(lists(&rows), "[0 [1]] [2] [3]");
    }
}
