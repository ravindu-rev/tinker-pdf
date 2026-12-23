//! Paragraphs that go from right to left, and those whose lines hold text of both
//! directions, read and edited (`docs/design/text-editing.md`, "The directions").

use std::ops::Range;
use std::sync::LazyLock;

use tinker_pdf::page_objects::{read, PageObjects, Paragraph};
use tinker_pdf::{DocumentBuilder, Glyph, LayoutWritingMode, PageBuilder, Tag};
use tinker_pdf_shape::bidi::{self, BaseDirection};
use BaseDirection::{LeftToRight, RightToLeft};

mod embed_support;
mod written_support;
use embed_support::Face;
use written_support::authored;

/// A face with a glyph for every letter shown here, each of them half an em wide.
static LETTERS: LazyLock<Face> = LazyLock::new(|| {
    let letters = (' '..='~').chain('\u{5D0}'..='\u{5EA}');
    let letters = letters.chain('\u{621}'..='\u{63A}');
    Face::covering("Letters", &letters.collect::<String>(), 500)
});

/// How wide each of them is at 10 points.
const WIDE: f64 = 5.0;

/// `text` with a letter of the alphabet that begins at `first` for each capital one, as
/// UAX #9 writes its examples.
fn turned(text: &str, first: char) -> String {
    let letter = |c: char| match c {
        'A'..='Z' => char::from_u32(first as u32 + (c as u32 - 'A' as u32)).expect("a letter"),
        c => c,
    };
    text.chars().map(letter).collect()
}

/// Of Hebrew, whose letters are of class `R`, and of Arabic, whose are of class `AL`.
fn hebrew(text: &str) -> String {
    turned(text, '\u{5D0}')
}

fn arabic(text: &str) -> String {
    turned(text, '\u{621}')
}

/// The characters `line` has of `text`, a paragraph that goes `way`, as UAX #9 draws them
/// from the left: the one that is drawn, and which byte of the text it is at.
fn as_drawn(text: &str, line: Range<usize>, way: BaseDirection) -> Vec<(char, usize)> {
    let paragraph = bidi::Paragraph::new(text, way);
    let at: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let place = |byte: usize| at.partition_point(|at| *at < byte);
    let line = paragraph.line(place(line.start)..place(line.end));
    let order = line.visual_order().iter();
    let shown = order.map(|place| {
        let c = text[at[*place]..].chars().next().expect("a character");
        let level = line.levels()[place - line.start()];
        (bidi::mirror(c, level).unwrap_or(c), at[*place])
    });
    shown.collect()
}

/// `lines`, those of a paragraph that goes `way`, each as that has it drawn.
fn lines_as_drawn(lines: &[&str], way: BaseDirection) -> Vec<Vec<(char, String)>> {
    let text = lines.join(" ");
    let mut at = 0;
    let lines = lines.iter().map(|line| {
        let of = at..at + line.len();
        at = of.end + 1;
        let drawn = as_drawn(&text, of, way).into_iter();
        let drawn = drawn.map(|(c, at)| {
            let is = text[at..].chars().next().expect("a character");
            (c, is.to_string())
        });
        drawn.collect()
    });
    lines.collect()
}

/// Draws `line` in `/F0` at 10 points from `x` on, each character by the glyph that shows
/// it and named as it is.
fn show(page: &mut PageBuilder, (x, y): (f64, f64), line: &[(char, String)]) {
    let glyphs = line.iter().map(|(c, is)| Glyph {
        id: LETTERS.glyph_of(*c).expect("a glyph"),
        text: is,
    });
    page.glyphs(b"F0", 10.0, x, y, &glyphs.collect::<Vec<Glyph<'_>>>());
}

/// Draws `lines`, those of a paragraph that goes `way`, 12 points from one to the next and
/// from the side it begins at in a column from 60 to 260.
fn set(page: &mut PageBuilder, y: f64, lines: &[&str], way: BaseDirection) {
    for (at, line) in lines_as_drawn(lines, way).iter().enumerate() {
        let wide = WIDE * line.len() as f64;
        let x = if way == RightToLeft {
            260.0 - wide
        } else {
            60.0
        };
        show(page, (x, y - 12.0 * at as f64), line);
    }
}

/// A page the builder drew by `draw`, with [`LETTERS`] for `/F0`.
#[track_caller]
fn page(label: &str, draw: impl FnOnce(&mut PageBuilder)) -> PageObjects {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"Letters", &LETTERS.truetype()));
    builder.add_page(400.0, 400.0, draw);
    let editor = authored(label, builder.finish()).editor();
    read(&editor, 0).expect("the page reads")
}

/// The texts of the lines of `paragraph`.
fn lines(paragraph: &Paragraph) -> Vec<&str> {
    paragraph.lines.iter().map(|line| &*line.text).collect()
}

/// A paragraph reads the way most of its lines say it goes, each of them as a line of one
/// that does: one that begins and ends in words of the other direction, and one whose first
/// number is drawn as what is on the line before it has it. As many lines saying the one as
/// the other are of the side they are flush with.
#[test]
fn a_line_is_read_as_its_paragraph_goes() {
    type Case = (BaseDirection, fn(&str) -> String, &'static [&'static str]);
    let cases: [Case; 10] = [
        (
            RightToLeft,
            hebrew,
            &["ONE TWO", "one THREE two", "FOUR FIVE"],
        ),
        (
            LeftToRight,
            hebrew,
            &["one two", "ONE three TWO", "four five"],
        ),
        (RightToLeft, hebrew, &["one TWO three", "FOUR"]),
        (LeftToRight, hebrew, &["ONE two THREE", "four"]),
        // Lines of one width are flush with both sides, and more of the letters go one way.
        (RightToLeft, hebrew, &["one TWO three", "FOUR FIVE SIX"]),
        (LeftToRight, hebrew, &["ONE two THREE", "four five six"]),
        (
            RightToLeft,
            hebrew,
            &["ONE two 25 AND (three)", "4 FOUR, five", "SIX."],
        ),
        // UAX #9, W2: a number after an Arabic letter, on the line before it as well, is
        // drawn with its sign at the left.
        (
            RightToLeft,
            arabic,
            &["THE RATE IS", "25% OF ALL", "WHAT THERE IS"],
        ),
        (
            RightToLeft,
            arabic,
            &["THE RATE IS", "one 25% two", "WHAT THERE IS"],
        ),
        // A line of neither.
        (
            RightToLeft,
            hebrew,
            &["ONE TWO THREE", "2026", "FOUR FIVE SIX"],
        ),
    ];
    for (way, script, shown) in cases {
        let shown: Vec<String> = shown.iter().map(|line| script(line)).collect();
        let shown: Vec<&str> = shown.iter().map(|line| &**line).collect();
        let page = page("lines of both directions", |page| {
            page.tagged(b"P", |page| set(page, 300.0, &shown, way));
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph of {shown:?}");
        };
        assert_eq!(lines(paragraph), shown, "{way:?}");
        assert_eq!(paragraph.rtl, way == RightToLeft, "{shown:?}");
    }
}

/// The way the structure tree says a paragraph goes (`/WritingMode`, 14.8.5.4) is the way
/// it is read, where its own lines say another.
#[test]
fn a_paragraph_goes_the_way_its_element_says() {
    let line = hebrew("one TWO three");
    for (mode, way) in [
        (None, LeftToRight),
        (Some(LayoutWritingMode::RlTb), RightToLeft),
        (Some(LayoutWritingMode::LrTb), LeftToRight),
    ] {
        let page = page("a declared direction", |page| {
            let tag = Tag::new(b"P");
            let tag = match mode {
                Some(mode) => tag.writing_mode(mode),
                None => tag,
            };
            page.tagged_with(&tag, |page| set(page, 300.0, &[&line], way));
        });
        let paragraph = &page.paragraphs()[0];
        assert_eq!(
            (&*paragraph.text, paragraph.rtl),
            (&*line, way == RightToLeft)
        );
    }
}

/// A line a sequence states the text of (14.9.4) reads as that, and each glyph as what it
/// shows of it, so that what stays of the line in an edit is known. The text says which way
/// the line goes, which its letters say otherwise.
#[test]
fn a_stated_line_is_read_glyph_by_glyph() {
    let shown = ["one TWO three", "four FIVE, 6%"].map(hebrew);
    let shown = [&*shown[0], &*shown[1]];
    for way in [RightToLeft, LeftToRight] {
        let page = page("lines that state their text", |page| {
            page.tagged(b"P", |page| {
                for (at, line) in lines_as_drawn(&shown, way).iter().enumerate() {
                    page.begin_stated(shown[at]);
                    // Two runs to a line, each of a part of it as it stands.
                    let (first, second) = line.split_at(6);
                    let y = 300.0 - 12.0 * at as f64;
                    show(page, (60.0, y), first);
                    show(page, (60.0 + 6.0 * WIDE, y), second);
                    page.end_stated();
                }
            });
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph");
        };
        assert_eq!(lines(paragraph), shown, "{way:?}");
        assert_eq!(paragraph.rtl, way == RightToLeft);
        for (line, text) in paragraph.lines.iter().zip(shown) {
            let said: String = line.runs.iter().map(|run| &*run.text).collect();
            assert_eq!(said, text);
            // Each run has of it what its own glyphs show, by the place of each.
            for run in &line.runs {
                assert_eq!(run.text.chars().count(), run.glyphs.len(), "{run:?}");
                assert!(run.stated.is_some());
            }
        }
    }
}

/// Text no element claims reads the way the lines of its column go together, a line that
/// begins and ends in words of the other direction among them, and is divided where a line
/// that is read so had room for more.
#[test]
fn untagged_lines_are_read_as_their_column_goes() {
    let first = [
        "THE HOUSE STANDS ON A HILL OVER THE TOWN",
        "linear TYPE THAT WAS CAST BY HAND lately",
        "AND THE RIVER GOES BY IT ON THREE SIDES,",
        "or 25% OF IT now.",
    ];
    let second = [
        "some OTHER TEXT BEGINS UNDER IT AND goes",
        "ON OVER ANOTHER TWO LINES, OF WHICH THIS",
        "IS THE LAST.",
    ];
    for (way, script) in [
        (RightToLeft, hebrew as fn(&str) -> String),
        (RightToLeft, arabic),
        // The same with the letters of the two directions changed about.
        (LeftToRight, |text| {
            let other = |c: char| match c.is_ascii_uppercase() {
                true => c.to_ascii_lowercase(),
                false => c.to_ascii_uppercase(),
            };
            hebrew(&text.chars().map(other).collect::<String>())
        }),
    ] {
        let paragraphs = [&first[..], &second[..]].map(|lines| {
            let lines = lines.iter().map(|line| script(line));
            lines.collect::<Vec<String>>()
        });
        let page = page("two paragraphs", |page| {
            let mut y = 300.0;
            for lines in &paragraphs {
                let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
                set(page, y, &lines, way);
                y -= 12.0 * lines.len() as f64;
            }
        });
        let read: Vec<Vec<&str>> = page.paragraphs().iter().map(lines).collect();
        assert_eq!(read, paragraphs, "{way:?}");
        let rtl = way == RightToLeft;
        assert!(page
            .paragraphs()
            .iter()
            .all(|paragraph| paragraph.rtl == rtl));
    }
}
