//! A paragraph broken into the lines that are the best together, held to every way that there
//! is to break it.
//!
//! A letter, a space and a hyphen are ten points wide each and a line is twelve high, in a
//! font of ten points.

use super::*;
use crate::flow::optimal::LOOKED;
use crate::LineBreaking;

const SHY: char = '\u{ad}';

fn optimal(tree: &BoxNode, width: f64) -> Layout {
    let mut options = Options::new(width, 4_000.0);
    options.line_breaking = LineBreaking::Optimal;
    layout(tree, &METRICS, &options, &Limits::DEFAULT).expect("it is laid out")
}

/// The lines of a page: the text of each, with a hyphen where it ends in one, and where it is.
fn lines_of(laid: &Layout) -> Vec<(String, f64, f64)> {
    let mut lines: Vec<(String, f64, f64)> = Vec::new();
    for run in &laid.pages[0].runs {
        let hyphen = if run.hyphenated { "-" } else { "" };
        let text = format!("{}{hyphen}", run.text.replace(SHY, ""));
        match lines.last_mut().filter(|line| line.2 == run.y) {
            Some(line) => line.0 += &text,
            None => lines.push((text, run.x, run.y)),
        }
    }
    lines
}

/// A paragraph as the search has it, and what is beside its lines: for so far down from the
/// top the lines have so much less.
#[derive(Clone, Debug)]
struct Paragraph {
    text: String,
    width: f64,
    indent: f64,
    align: TextAlign,
    beside: Option<(f64, f64)>,
}

impl Paragraph {
    fn tree(&self) -> BoxNode {
        let mut style = block();
        style.text_align = self.align;
        style.text_indent = LengthPercentage::Px(self.indent);
        let mut inside = vec![text(&self.text)];
        if let Some((width, height)) = self.beside {
            let mut float = floated(Float::Left, width);
            float.height = basis(height);
            inside.insert(0, BoxNode::element(float, Vec::new()));
        }
        BoxNode::element(style, inside)
    }

    /// How wide a line is that would begin `y` down with a word so wide, and where it is.
    fn room(&self, y: f64, word: f64, is_first: bool) -> (f64, f64) {
        let indent = if is_first { self.indent } else { 0.0 };
        match self.beside {
            Some((width, height)) if y < height => {
                let narrow = self.width - width - indent;
                match word > narrow && word <= self.width - indent {
                    true => (self.width - indent, height),
                    false => (narrow, y),
                }
            }
            _ => (self.width - indent, y),
        }
    }

    /// The demerits of a line as the design states them.
    fn demerits(&self, line: &str, width: f64, is_last: bool) -> f64 {
        if is_last {
            return 1.0;
        }
        let slack = width - wide(line);
        let stretch = match self.align {
            // A sixteenth of an em where there is no space.
            TextAlign::Justify => (5.0 * line.matches(' ').count() as f64).max(0.625),
            TextAlign::Center => 20.0,
            _ => 10.0,
        };
        let badness = match slack / stretch {
            ratio if ratio > 5.0 => 2_500.0 * ratio,
            ratio => 100.0 * ratio.powi(3),
        };
        let penalty = if line.ends_with('-') { 50.0 } else { 0.0 };
        (1.0 + badness + penalty).powi(2)
    }

    /// The least demerits of the text from the piece at `from` on, every way there is tried:
    /// the line that begins there is `y` down, after one that ended in a hyphen or not. With
    /// the lines that come to them.
    fn best(&self, pieces: &[String], from: usize, y: f64, hyphen: bool) -> (f64, Vec<String>) {
        if from == pieces.len() {
            return (0.0, Vec::new());
        }
        let first = shown(&pieces[from..=from], from + 1 == pieces.len());
        let (width, y) = self.room(y, wide(&first), from == 0);
        let mut least = (f64::INFINITY, Vec::new());
        for to in from + 1..=pieces.len() {
            let is_last = to == pieces.len();
            let line = shown(&pieces[from..to], is_last);
            if wide(&line) > width {
                continue;
            }
            let both = hyphen && line.ends_with('-') && !is_last;
            let own = self.demerits(&line, width, is_last) + if both { 3_000.0 } else { 0.0 };
            let (rest, mut lines) = self.best(pieces, to, y + 12.0, line.ends_with('-'));
            if own + rest < least.0 {
                lines.insert(0, line);
                least = (own + rest, lines);
            }
        }
        least
    }

    /// What the lines come to that a layout has.
    fn total(&self, lines: &[(String, f64, f64)]) -> f64 {
        let (mut y, mut hyphen, mut total) = (0.0, false, 0.0);
        for (at, (line, ..)) in lines.iter().enumerate() {
            let is_last = at + 1 == lines.len();
            let word = line.split_inclusive([' ', '-']).next().unwrap_or_default();
            let (width, top) = self.room(y, wide(word.trim_end()), at == 0);
            assert!(
                wide(line) <= width,
                "{line:?} is wider than {width}: {self:?}"
            );
            total += self.demerits(line, width, is_last);
            if hyphen && line.ends_with('-') {
                total += 3_000.0;
            }
            hyphen = line.ends_with('-');
            y = top + 12.0;
        }
        total
    }
}

fn wide(line: &str) -> f64 {
    10.0 * line.chars().count() as f64
}

/// A line of pieces, each a word with the space after it or a part of one up to a soft
/// hyphen, as it is shown: without the space at its end, and with a hyphen where a word is
/// broken.
fn shown(pieces: &[String], is_last: bool) -> String {
    let all = pieces.concat();
    let hyphen = if all.ends_with(SHY) && !is_last {
        "-"
    } else {
        ""
    };
    format!("{}{hyphen}", all.replace(SHY, "").trim_end())
}

/// The pieces of a text that a line may end after.
fn pieces(text: &str) -> Vec<String> {
    text.split_inclusive([' ', SHY])
        .map(str::to_owned)
        .collect()
}

/// Numbers that are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, many: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % many as u64) as usize
    }
}

/// **The lines of a paragraph are those of the least demerits in all**: what they come to is
/// what the best of all the ways to break it comes to, for texts of every sort — justified,
/// ragged and centred, with an indent, with soft hyphens, and beside a float that the lines
/// over its end are shorter for.
#[test]
fn no_way_to_break_a_paragraph_is_better() {
    let mut better = 0;
    for seed in 0..600u64 {
        let mut next = Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let words: Vec<String> = (0..4 + next.below(8))
            .map(|_| {
                let word = "abcdefghij"[..1 + next.below(9)].to_owned();
                match word.len() > 4 && next.below(3) == 0 {
                    true => format!("{}{SHY}{}", &word[..3], &word[3..]),
                    false => word,
                }
            })
            .collect();
        let paragraph = Paragraph {
            text: words.join(" "),
            width: 100.0 + 10.0 * next.below(12) as f64,
            indent: [0.0, 0.0, 5.0][next.below(3)],
            align: [TextAlign::Justify, TextAlign::Left, TextAlign::Center][next.below(3)],
            beside: match next.below(4) {
                0 => Some((
                    30.0 + 10.0 * next.below(3) as f64,
                    12.0 * (1 + next.below(4)) as f64,
                )),
                _ => None,
            },
        };
        let tree = paragraph.tree();
        let laid = optimal(&tree, paragraph.width);
        conserved(&tree, &laid);
        let lines = lines_of(&laid);
        let (least, best) = paragraph.best(&pieces(&paragraph.text), 0, 0.0, false);
        let total = paragraph.total(&lines);
        assert!(
            (total - least).abs() < 1e-6 * least,
            "{total} and not {least}: {lines:?} and not {best:?}, of {paragraph:?}"
        );
        let greedy = paragraph.total(&lines_of(&run(&tree, paragraph.width, 4_000.0)));
        assert!(greedy >= least * (1.0 - 1e-9), "{paragraph:?}");
        better += usize::from(greedy > least * 1.01);
    }
    assert!(better > 80, "{better} are better for it");
}

/// The first line gives up what it has room for, so that the ones after it are not as short.
#[test]
fn a_line_is_not_filled_where_the_next_is_the_worse_for_it() {
    let paragraph = |text: &str| Paragraph {
        text: text.to_owned(),
        width: 60.0,
        indent: 0.0,
        align: TextAlign::Left,
        beside: None,
    };
    let own = paragraph("aaa bb cc ddddd");
    let texts = |laid: &Layout| -> Vec<String> {
        lines_of(laid).into_iter().map(|(text, ..)| text).collect()
    };
    assert_eq!(
        texts(&run(&own.tree(), 60.0, 400.0)),
        ["aaa bb", "cc", "ddddd"]
    );
    assert_eq!(
        texts(&optimal(&own.tree(), 60.0)),
        ["aaa", "bb cc", "ddddd"]
    );
}

/// A line with room for much more is the worse the more that is, justified or ragged: one word
/// is not alone on a line where the text is as well broken with others beside it, though the
/// line is far too loose with them.
#[test]
fn a_word_is_not_left_alone_where_others_have_room_beside_it() {
    // What the first has no room for has room for the others beside it, so that the lines are
    // as many either way and the last is as good.
    let body = "aa bbb cc ddddddddddddd";
    for align in [TextAlign::Justify, TextAlign::Left, TextAlign::Center] {
        let own = Paragraph {
            text: body.to_owned(),
            width: 200.0,
            indent: 0.0,
            align,
            beside: None,
        };
        let lines = lines_of(&optimal(&own.tree(), own.width));
        let texts: Vec<&str> = lines.iter().map(|(text, ..)| text.as_str()).collect();
        assert_eq!(texts, ["aa bbb cc", "ddddddddddddd"], "{align:?}");
    }
    // A line that nothing can be done about leaves the others of its paragraph as good as they
    // are without it: here the word before one that no more goes on a line with.
    let rest = "aaa bbbb cc dddd eee ff gggg hh iii jjjj kk lll mmmm nn ooo";
    let long = "z".repeat(39);
    let own = |text: String| Paragraph {
        text,
        width: 400.0,
        indent: 0.0,
        align: TextAlign::Justify,
        beside: None,
    };
    let texts = |own: &Paragraph| -> Vec<String> {
        let lines = lines_of(&optimal(&own.tree(), own.width)).into_iter();
        lines.map(|(text, ..)| text).collect()
    };
    let with = texts(&own(format!("see {long} {rest}")));
    assert_eq!(with[..2], ["see".to_owned(), long]);
    assert_eq!(with[2..], texts(&own(rest.to_owned())));
}

/// Each part of a text with a break that is forced is broken by itself, and so is what is
/// either side of a piece that no line has room for, which is the line that it is without this.
#[test]
fn a_forced_break_and_a_piece_too_long_begin_anew() {
    let mut style = block();
    style.white_space = WhiteSpace::PreLine;
    let tree = |body: &str| {
        let own = BoxNode::text(style.clone(), body);
        BoxNode::element(style.clone(), vec![own])
    };
    let texts = |body: &str| -> Vec<String> {
        let tree = tree(body);
        let laid = optimal(&tree, 60.0);
        conserved(&tree, &laid);
        lines_of(&laid).into_iter().map(|(text, ..)| text).collect()
    };
    let part = "aaa bb cc ddddd";
    let lines = ["aaa", "bb cc", "ddddd"];
    assert_eq!(texts(&format!("{part}\n{part}")), [lines, lines].concat());
    let long = "eeeeeeeeeeee";
    let expected = [&lines[..], &[long], &lines[..]].concat();
    assert_eq!(texts(&format!("{part} {long} {part}")), expected);
}

/// A trial of how wide a text is asks what it did, so a box is as wide as it was; and a
/// paragraph with a line that has room for more than is looked at is broken as it was.
#[test]
fn what_is_past_the_bounds_is_broken_line_by_line() {
    let body = "a ".repeat(2_000);
    let tree = para(&body);
    assert_eq!(
        lines_of(&optimal(&tree, 6_000.0)),
        lines_of(&run(&tree, 6_000.0, 4_000.0))
    );
    let float = float_box(Float::Left, 40.0, "x");
    let mut float = float;
    float.style.width = Size::Auto;
    let shrunk = BoxNode::element(block(), vec![float, text("aaa bb cc ddddd")]);
    let at = |laid: &Layout| lines_of(laid)[1].1;
    assert_eq!(at(&optimal(&shrunk, 80.0)), at(&run(&shrunk, 80.0, 400.0)));
}

/// What a paragraph costs is what it holds: the lines looked at for a text of ten times as
/// many words are ten times as many, beside floats too, whose every line is somewhere else
/// than it is taken to be, for it is higher than the strut.
#[test]
fn a_long_paragraph_costs_what_it_holds() {
    let looked = |words: usize, is_beside: bool| {
        let mut inside = Vec::new();
        if is_beside {
            let mut float = floated(Float::Left, 40.0);
            float.height = basis(12.0 * words as f64);
            inside.push(BoxNode::element(float, Vec::new()));
        }
        let mut high = base();
        high.line_height = LineHeight::Px(15.0);
        let one = |at: usize| match at % 5 {
            0 => BoxNode::element(high.clone(), vec![text("aaaa ")]),
            _ => text(["bb ", "ccccc ", "d ", "eee "][at % 5 - 1]),
        };
        inside.extend((0..words).map(one));
        let tree = BoxNode::element(block(), inside);
        let before = LOOKED.with(|looked| looked.get());
        let laid = optimal(&tree, 200.0);
        conserved(&tree, &laid);
        LOOKED.with(|looked| looked.get()) - before
    };
    for is_beside in [false, true] {
        let (few, many) = (looked(300, is_beside), looked(3_000, is_beside));
        assert!(few > 300, "{few} lines are looked at");
        assert!(many < 11 * few, "{many} and not ten times {few}");
    }
}
