//! Which of the characters of a text stated for all the glyphs of a sequence (14.9.4)
//! each of them stands for: a line of that text is drawn as UAX #9 has it, and compared
//! with what stands there (`docs/design/text-editing.md`, "What it reads as").

use std::ops::Range;

use tinker_pdf_shape::bidi::{self, BaseDirection, Level};
use tinker_pdf_shape::unicode::{bidi_class, default_ignorable, BidiClass};

use super::setting::SOFT_HYPHEN;
use super::stretch::Unit;
use super::words::as_one;

/// What is drawn of a stated text by one glyph or more, or by none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Letter,
    /// White space, which may stand there with nothing that shows it.
    Blank,
    /// What a line has nothing to show of: a soft hyphen inside it, and what is never
    /// to be seen.
    Unseen,
}

/// A character of a text, with the marks after it and what is never to be seen.
#[derive(Clone, Debug)]
struct Cluster {
    of: Range<usize>,
    kind: Kind,
    level: Level,
}

/// Whether `c` is never to be seen: a soft hyphen is, where a line ends in it.
fn is_unseen(c: char) -> bool {
    default_ignorable(c) && c != SOFT_HYPHEN
}

/// Whether `c` goes with the character before it, and has no place of its own.
fn rides(c: char) -> bool {
    bidi_class(c) == BidiClass::NSM || is_unseen(c)
}

/// `text` as a line of its own, of a paragraph that goes `goes`; `None` down a column.
fn clusters(text: &str, goes: Option<BaseDirection>) -> Vec<Cluster> {
    let goes = goes.map(|goes| bidi::Paragraph::new(&as_one(text), goes));
    let line = goes.as_ref().map(|goes| goes.line(0..goes.len()));
    let level = |place: usize| {
        let (goes, line) = goes.as_ref().zip(line.as_ref())?;
        let own = line.levels().get(place).copied();
        own.filter(|_| !goes.is_removed(place))
    };
    let base = goes
        .as_ref()
        .map_or(Level::LTR, bidi::Paragraph::base_level);
    let mut out: Vec<Cluster> = Vec::new();
    for (place, (at, c)) in text.char_indices().enumerate() {
        let end = at + c.len_utf8();
        let before = out.last().map_or(base, |last| last.level);
        match out.last_mut().filter(|_| rides(c)) {
            Some(last) => last.of.end = end,
            None => out.push(Cluster {
                of: at..end,
                kind: match c {
                    c if c.is_whitespace() => Kind::Blank,
                    c if default_ignorable(c) => Kind::Unseen,
                    _ => Kind::Letter,
                },
                level: level(place).unwrap_or(before),
            }),
        }
    }
    out
}

/// Whether a glyph that says `shown` is what draws `text`: a bracket may be named by the
/// one that draws it from right to left, a hyphen draws a soft one, and which of two marks
/// over a letter comes first is the producer's habit.
fn alike(shown: &str, text: &str) -> bool {
    let is_hyphen = |c| matches!(c, '-' | SOFT_HYPHEN | '\u{2010}' | '\u{2011}');
    let parts = |of: &str| {
        let seen = of.chars().filter(|c| !is_unseen(*c));
        let mark = |c: &char| bidi_class(*c) == BidiClass::NSM;
        let (mut marks, letters): (Vec<char>, Vec<char>) = seen.partition(mark);
        crate::sort::ascending(&mut marks);
        (letters, marks)
    };
    let same = |(a, b): (&char, &char)| {
        a == b || bidi::mirror(*a, Level::RTL) == Some(*b) || (is_hyphen(*a) && is_hyphen(*b))
    };
    let ((shown, over), (text, marks)) = (parts(shown), parts(text));
    shown.len() == text.len() && over == marks && shown.iter().zip(&text).all(same)
}

/// Glyphs that show a stated text between them.
#[derive(Debug)]
pub(super) struct Shared {
    /// As they stand, each with what it shows of the text, and what nothing shows that
    /// stands between two of them. Together they read as all of it, but for white space at
    /// an end of the line that nothing shows.
    pub(super) units: Vec<Unit>,
    /// The place of each among them, in the order they read.
    pub(super) order: Vec<usize>,
    /// How much white space is only stated, or only shown.
    pub(super) misses: usize,
}

/// `units`, all that a sequence shows and as they stand, each with what it shows of `text`,
/// which that states; `None` where a paragraph that goes `goes`, or down a column for
/// `None`, has it drawn otherwise. White space that is not shown at one of the two ends is
/// none there where `at_edge` says that nothing stands beside it.
pub(super) fn shared(
    units: &[Unit],
    text: &str,
    goes: Option<BaseDirection>,
    at_edge: [bool; 2],
) -> Option<Shared> {
    let clusters = clusters(text, goes);
    let levels: Vec<Level> = clusters.iter().map(|cluster| cluster.level).collect();
    let stand = bidi::reorder(&levels);
    let is_kind = |at: usize, kind: Kind| {
        let own = stand.get(at).and_then(|cluster| clusters.get(*cluster));
        own.is_some_and(|own| own.kind == kind)
    };

    // As they stand, each at the level of what it shows, and by which of them each of the
    // text's characters is shown.
    let mut out: Vec<(Unit, Option<Level>)> = Vec::with_capacity(units.len());
    let mut shown: Vec<Option<usize>> = vec![None; clusters.len()];
    let (mut at, mut misses) = (0, 0);
    let level = |at: usize| {
        let own = stand.get(at).and_then(|cluster| clusters.get(*cluster));
        own.map(|own| own.level)
    };
    let mut show = |at: Range<usize>, by: usize| {
        for cluster in stand.get(at).unwrap_or_default() {
            if let Some(own) = shown.get_mut(*cluster) {
                *own = Some(by);
            }
        }
    };
    let space = |glyph: usize, stated: Option<usize>| Unit {
        glyphs: glyph..glyph,
        text: String::new(),
        gap: 0.0,
        stated,
        is_one: false,
    };
    for unit in units {
        if unit.text.chars().all(is_unseen) {
            out.push((unit.clone(), None));
            continue;
        }
        if unit.is_blank() {
            let most = unit.text.chars().count();
            let count = (at..).take_while(|at| is_kind(*at, Kind::Blank)).take(most);
            let count = count.count();
            if count > 0 {
                show(at..at + count, out.len());
                out.push((unit.clone(), level(at)));
            } else {
                misses += 1;
                // A space that only stands between two is none.
                if !unit.glyphs.is_empty() {
                    out.push((unit.clone(), None));
                }
            }
            at += count;
            continue;
        }
        let is_hyphen = alike("-", &unit.text);
        loop {
            if is_kind(at, Kind::Blank) {
                misses += 1;
                if !out.is_empty() || !at_edge[0] {
                    show(at..at + 1, out.len());
                    out.push((space(unit.glyphs.start, unit.stated), level(at)));
                }
            } else if !(is_kind(at, Kind::Unseen) && !is_hyphen) {
                break;
            }
            at += 1;
        }
        let count = 1 + unit.text.chars().skip(1).filter(|c| !rides(*c)).count();
        let own = stand.get(at..at + count)?;
        let (first, last) = (*own.iter().min()?, *own.iter().max()?);
        let of = clusters.get(first)?.of.start..clusters.get(last)?.of.end;
        if last - first + 1 != count || !alike(&unit.text, text.get(of)?) {
            return None;
        }
        show(at..at + count, out.len());
        out.push((unit.clone(), level(at)));
        at += count;
    }
    // What nothing shows after them.
    while at < stand.len() {
        if is_kind(at, Kind::Letter) {
            return None;
        }
        if is_kind(at, Kind::Blank) {
            misses += 1;
            if let Some(last) = units.last().filter(|_| !at_edge[1]) {
                show(at..at + 1, out.len());
                out.push((space(last.glyphs.end, last.stated), level(at)));
            }
        }
        at += 1;
    }

    // What says nothing goes with what stands before it.
    let first = out.iter().find_map(|(_, level)| *level);
    let mut last = first.unwrap_or(Level::LTR);
    let levels = out.iter().map(|(_, level)| {
        last = level.unwrap_or(last);
        last
    });
    let order = bidi::reorder(&levels.collect::<Vec<Level>>());

    // Each has what it shows, and what of the text is not to be seen the one before that.
    let mut units: Vec<Unit> = out.into_iter().map(|(unit, _)| unit).collect();
    for unit in &mut units {
        unit.text.clear();
    }
    let (mut read, mut unseen) = (Vec::with_capacity(units.len()), String::new());
    for (cluster, by) in clusters.iter().zip(shown) {
        let says = text.get(cluster.of.clone())?;
        let by = match cluster.kind {
            Kind::Unseen => by.or_else(|| read.last().copied()),
            _ => by,
        };
        match by {
            Some(by) => {
                if read.last() != Some(&by) {
                    read.push(by);
                }
                let own = units.get_mut(by)?;
                own.text.push_str(&unseen);
                own.text.push_str(says);
                unseen.clear();
            }
            None if cluster.kind == Kind::Unseen => unseen.push_str(says),
            None => {}
        }
    }
    let says = |at: &usize| units.get(*at).is_some_and(|unit| !unit.text.is_empty());
    let same = order.iter().copied().filter(says).eq(read);
    same.then_some(Shared {
        units,
        order,
        misses,
    })
}

#[cfg(test)]
mod tests {
    use BaseDirection::{LeftToRight, RightToLeft};

    use super::*;

    /// `text` with a Hebrew letter for each capital one, as UAX #9 writes its examples.
    fn hebrew(text: &str) -> String {
        let letter = |c: char| match c {
            'A'..='Z' => char::from_u32(0x5D0 + (c as u32 - 'A' as u32)).expect("a letter"),
            c => c,
        };
        text.chars().map(letter).collect()
    }

    /// What `shown` stands for of `text`, as [`shared`] has it: glyphs as they stand, `_`
    /// between two for a space that only parts them and `.` for one that says nothing.
    /// Each of them as the text has it, in the order it reads, what nothing shows in
    /// brackets; and how much white space is only stated or only shown.
    fn told(shown: &[&str], text: &str, goes: BaseDirection) -> Option<(Vec<String>, usize)> {
        let mut place = 0;
        let units = shown.iter().map(|shown| {
            let glyphs = usize::from(*shown != "_");
            place += glyphs;
            Unit {
                glyphs: place - glyphs..place,
                text: hebrew(&shown.replace('_', " ").replace('.', "")),
                gap: 0.0,
                stated: Some(0),
                is_one: false,
            }
        });
        let units: Vec<Unit> = units.collect();
        let shared = shared(&units, &hebrew(text), Some(goes), [true; 2])?;
        let read = shared.order.iter().map(|at| &shared.units[*at]);
        let all: String = read.clone().map(|unit| &*unit.text).collect();
        assert_eq!(all.trim(), hebrew(text).trim(), "{text:?} is read whole");
        let says = read.map(|unit| {
            let says = unit.text.chars().map(|c| match c {
                '\u{5D0}'..='\u{5E9}' => {
                    char::from_u32('A' as u32 + (c as u32 - 0x5D0)).expect("a letter")
                }
                c => c,
            });
            let says: String = says.collect();
            if unit.glyphs.is_empty() {
                format!("[{says}]")
            } else {
                says
            }
        });
        Some((says.collect(), shared.misses))
    }

    /// **Each glyph has what it shows of the text**, whichever way the paragraph goes that
    /// has it drawn so; and one that has it drawn otherwise shares nothing out.
    #[test]
    fn a_text_is_shared_out_as_it_is_drawn() {
        type Case<'a> = (&'a [&'a str], &'a str, &'a [&'a str]);
        let left: [Case<'_>; 8] = [
            (&["o", "ffi", "c", "e"], "office", &["o", "ffi", "c", "e"]),
            (&["a", " ", "B", "A"], "a AB", &["a", " ", "A", "B"]),
            // A soft hyphen shows nothing inside a line, and a hyphen at its end.
            (
                &["h", "y", "p", "h"],
                "hy\u{AD}ph",
                &["h", "y\u{AD}", "p", "h"],
            ),
            (&["h", "y", "-"], "hy\u{AD}", &["h", "y", "\u{AD}"]),
            // What only parts two is the space there is.
            (&["a", "_", "b"], "a b", &["a", "[ ]", "b"]),
            (&["a", "b"], "a b", &["a", "[ ]", "b"]),
            // What says nothing stays where it is.
            (&["a", ".", " ", "b"], "a b", &["a", "", " ", "b"]),
            // A joiner is of the letter before it.
            (&["a", "b"], "a\u{200D}b", &["a\u{200D}", "b"]),
        ];
        let right: [Case<'_>; 8] = [
            (
                &["t", "w", "o", " ", "B", "A", " ", "o", "n", "e"],
                "one AB two",
                &["o", "n", "e", " ", "A", "B", " ", "t", "w", "o"],
            ),
            // A ligature, whose letters it has in the order they read.
            (&["D", "BC", "A"], "ABCD", &["A", "BC", "D"]),
            // Brackets named as they are typed, and by the glyphs that show them.
            (&[")", "A", "("], "(A)", &["(", "A", ")"]),
            (&["(", "A", ")"], "(A)", &["(", "A", ")"]),
            // Two marks over a letter, whichever is written first.
            (
                &["B", "A\u{5BC}\u{5B8}"],
                "A\u{5B8}\u{5BC}B",
                &["A\u{5B8}\u{5BC}", "B"],
            ),
            // White space at the end of a line stands at its left.
            (&[" ", "B", "A"], "AB ", &["A", "B", " "]),
            (&["B", "A"], "AB ", &["A", "B"]),
            // What says nothing goes with what stands at its left.
            (&["2", "1", ".", "A"], "A21", &["A", "2", "1", ""]),
        ];
        let ways = [(LeftToRight, &left[..]), (RightToLeft, &right[..])];
        for (way, cases) in ways {
            for (shown, text, read) in cases {
                let told = told(shown, text, way);
                let (units, _) = told.unwrap_or_else(|| panic!("{shown:?} has {text:?}"));
                assert_eq!(units, *read, "{shown:?} {text:?}");
            }
        }

        let one = ["t", "w", "o", " ", "B", "A", " ", "o", "n", "e"];
        for (shown, text, way) in [
            (&one[..], "one AB two", LeftToRight),
            (&["B", "A"], "BA", RightToLeft),
            (&["x", "y"], "fi", LeftToRight),
            (&["a", "b", "c"], "ab", LeftToRight),
            (&["a", "b"], "abc", LeftToRight),
            (&["a", "b"], "", LeftToRight),
        ] {
            assert!(told(shown, text, way).is_none(), "{shown:?} {text:?}");
        }
    }

    /// White space that is stated and not shown, or shown and not stated, tells which way
    /// a line goes that is drawn alike in both but for that.
    #[test]
    fn white_space_that_is_amiss_is_counted() {
        for (shown, text, way, misses) in [
            (&["a", " ", "b"][..], "a b", LeftToRight, 0),
            (&["a", "b"], "a b", LeftToRight, 1),
            (&["a", "_", "b"], "ab", LeftToRight, 1),
            (&[" ", "a", "b"], "ab ", RightToLeft, 0),
            (&[" ", "a", "b"], "ab ", LeftToRight, 2),
        ] {
            let (_, found) = told(shown, text, way).expect("it is drawn so");
            assert_eq!(found, misses, "{shown:?} {text:?}");
        }
    }
}
