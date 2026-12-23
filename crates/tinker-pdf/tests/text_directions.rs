//! Paragraphs that go from right to left, and those whose lines hold text of both
//! directions, read and edited (`docs/design/text-editing.md`, "The directions").

use std::ops::Range;
use std::sync::LazyLock;

use tinker_pdf::page_objects::{read, ObjectKind, PageObjects, Paragraph};
use tinker_pdf::shaping::{write_run, Run};
use tinker_pdf::{
    Alignment, Document, DocumentBuilder, Glyph, LayoutWritingMode, PageBuilder, Tag,
};
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{self, BaseDirection};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::Shaper;
use BaseDirection::{LeftToRight, RightToLeft};

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use embed_support::Face;
use text_edit_support::{reworded, seen, SANS};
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

/// A document of one page the builder drew by `draw`, with [`LETTERS`] for `/F0`, all of it.
#[track_caller]
fn document(label: &str, draw: impl FnOnce(&mut PageBuilder)) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_cid_font(b"F0", b"Letters", &LETTERS.truetype()));
    builder.add_page(400.0, 400.0, draw);
    authored(label, builder.finish())
}

/// That page.
#[track_caller]
fn page(label: &str, draw: impl FnOnce(&mut PageBuilder)) -> PageObjects {
    read(&document(label, draw).editor(), 0).expect("the page reads")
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

/// Noto Sans Arabic, unpacked.
static ARABIC: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let face = include_bytes!(
        "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSansArabic-Regular.woff2"
    );
    tinker_pdf_font::woff::decode(face, 1 << 22).expect("the face unpacks")
});

/// The font and the face `c`, or white space or a sign after it, is shown in: `/C0`,
/// Liberation Sans, for Latin and Hebrew, and `/C1` for Arabic.
fn font_of(c: char) -> Option<(&'static [u8], &'static [u8])> {
    match c {
        'A'..='Z' | 'a'..='z' | '\u{5D0}'..='\u{5EA}' => Some((b"C0", &SANS)),
        '\u{600}'..='\u{6FF}' => Some((b"C1", &ARABIC)),
        _ => None,
    }
}

/// `line` in parts of one font each, in the order they read: what is of either is of that of
/// the letter before it.
fn parts(line: &str) -> Vec<(&'static [u8], &'static [u8], &str)> {
    let first = line.chars().find_map(font_of);
    let (mut font, mut from) = (first.expect("a letter"), 0);
    let mut out = Vec::new();
    for (at, c) in line.char_indices() {
        let own = font_of(c).unwrap_or(font);
        if own.0 != font.0 {
            out.push((font.0, font.1, &line[from..at]));
            (font, from) = (own, at);
        }
    }
    out.push((font.0, font.1, &line[from..]));
    out
}

/// How long `part`, shaped by `face`, is at 10 points.
fn wide(face: &[u8], part: &str) -> f64 {
    let sfnt = Sfnt::parse(face).expect("the face reads");
    let shaper = Shaper::new(&sfnt);
    let runs = itemize(part, &bidi::Paragraph::new(part, RightToLeft));
    let glyphs = runs
        .iter()
        .flat_map(|run| shaper.shape(part, run).glyphs().to_vec());
    let units: i32 = glyphs.map(|glyph| glyph.x_advance).sum();
    f64::from(units) * 10.0 / f64::from(sfnt.units_per_em)
}

/// How long `text` is by its parts.
fn long(text: &str) -> f64 {
    let parts = parts(text).into_iter();
    parts.map(|(_, face, part)| wide(face, part)).sum()
}

/// `text` in lines of as many words as `measure` holds.
fn broken(text: &str, measure: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(line) if long(&format!("{line} {word}")) <= measure => {
                *line = format!("{line} {word}");
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// A document of one page, `lines` in a `P` of it: those of a paragraph that goes from right
/// to left and begins at 260 points, 12 from one to the next, each drawn from its first
/// part on.
#[track_caller]
fn typeset(label: &str, lines: &[String]) -> Document {
    let mut builder = text_edit_support::builder();
    assert!(builder.add_cid_font(b"C1", b"NotoSansArabic", &ARABIC));
    let mut shown = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let mut x = 260.0;
        for (font, face, part) in parts(line) {
            x -= wide(face, part);
            let sfnt = Sfnt::parse(face).expect("the face reads");
            let run = Run {
                font,
                shaper: Shaper::new(&sfnt),
                size: 10.0,
                matrix: [1.0, 0.0, 0.0, 1.0, x, 300.0 - 12.0 * at as f64],
                text: part,
                direction: RightToLeft,
                colour: None,
            };
            assert!(write_run(&mut builder, &mut shown, &run));
        }
    }
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| page.raw(&shown));
    });
    authored(label, builder.finish())
}

/// What each line of `document`'s first page shows from the left to the right, without its
/// white space: each glyph as it reads.
fn drawn(document: &Document) -> Vec<String> {
    let mut lines: Vec<(f64, String)> = Vec::new();
    for glyph in seen(document, 0) {
        match lines.last_mut() {
            Some((y, line)) if (*y - glyph.at.1).abs() < 0.01 => *line += &glyph.text,
            _ => lines.push((glyph.at.1, glyph.text)),
        }
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// The same of `lines`, those of a paragraph that goes `way`, by UAX #9.
fn as_uax_9_has(lines: &[&str], way: BaseDirection) -> Vec<String> {
    let lines = lines_as_drawn(lines, way).into_iter();
    let lines = lines.map(|line| line.into_iter().map(|(_, is)| is).collect::<String>());
    lines.map(|line| line.replace(' ', "")).collect()
}

/// `document` with its one paragraph saying `text`, which it reads as then, going `way`.
#[track_caller]
fn given(label: &str, document: &Document, text: &str, way: BaseDirection) -> Document {
    let edited = reworded(label, document, &[(0, text)]);
    let page = read(&edited.editor(), 0).expect("the page reads");
    let [paragraph] = page.paragraphs() else {
        panic!("{label}: one paragraph");
    };
    assert_eq!(
        (&*paragraph.text, paragraph.rtl),
        (text, way == RightToLeft),
        "{label}"
    );
    edited
}

/// **A line stands as the levels of its paragraph have it there**, those of UAX #9 over all
/// of the text: where a word that changes has what stands beside it on another line drawn
/// the other way about, that line is laid out again as well.
#[test]
fn a_line_stands_by_the_levels_of_its_paragraph() {
    type Case = (
        BaseDirection,
        fn(&str) -> String,
        &'static [&'static str],
        &'static [&'static str],
    );
    let cases: [Case; 7] = [
        // UAX #9, W2: after an Arabic letter a number is another, and its sign apart from it.
        (
            RightToLeft,
            arabic,
            &["ONE TWO THREE FOUR a", "25% OF IT ALL"],
            &["ONE TWO THREE FOUR", "25% OF IT ALL"],
        ),
        (
            RightToLeft,
            arabic,
            &["ONE TWO THREE FOUR", "25% OF IT", "AND ANOTHER LINE THEN"],
            &["ONE TWO THREE FOUR a", "25% OF IT", "AND ANOTHER LINE THEN"],
        ),
        // The brackets round a word on two lines are of what stands before the first and of
        // what the two hold (N0), so what changes on one line turns what is on the other.
        (
            RightToLeft,
            hebrew,
            &["ONE TWO abc (two", "three four) FIVE SIX"],
            &["ONE TWO ABC (two", "three four) FIVE SIX"],
        ),
        (
            RightToLeft,
            hebrew,
            &["ONE TWO abc (two", "three FOUR) FIVE SIX"],
            &["ONE TWO abc (two", "three four) FIVE SIX"],
        ),
        // What goes neither way is of the words on both sides of it.
        (
            LeftToRight,
            hebrew,
            &["one two ABC -", "three four five"],
            &["one two ABC -", "THREE four five"],
        ),
        (
            RightToLeft,
            hebrew,
            &["ONE TWO abc -", "THREE FOUR FIVE"],
            &["ONE TWO abc -", "three FOUR FIVE"],
        ),
        // Words of the other direction in the middle of a line, and numbers in those.
        (
            RightToLeft,
            hebrew,
            &["ONE two three FOUR", "FIVE six 7 SEVEN", "EIGHT 9, TEN"],
            &["ONE two four FOUR", "FIVE 6 SEVEN six", "SEVEN 9, TEN"],
        ),
    ];
    for (way, script, was, is) in cases {
        let [was, is] = [was, is].map(|lines| {
            let lines = lines.iter().map(|line| script(line));
            lines.collect::<Vec<String>>()
        });
        let [was, is] = [&was, &is].map(|lines| {
            let lines = lines.iter().map(|line| &**line);
            lines.collect::<Vec<&str>>()
        });
        let label = format!("{was:?} given {is:?}");
        let document = document(&label, |page| {
            let mode = match way {
                RightToLeft => LayoutWritingMode::RlTb,
                _ => LayoutWritingMode::LrTb,
            };
            let tag = Tag::new(b"P").writing_mode(mode);
            page.tagged_with(&tag, |page| set(page, 300.0, &was, way));
        });
        assert_eq!(drawn(&document), as_uax_9_has(&was, way), "{label}");
        let edited = reworded(&label, &document, &[(0, &is.join(" "))]);
        assert_eq!(drawn(&edited), as_uax_9_has(&is, way), "{label}");
    }
}

/// A line feed ends a paragraph to UAX #9 (P1), and so does a line that ended by itself: a
/// number after either is read by itself, and not after the Arabic letters above it, and
/// stays so whatever else changes.
#[test]
fn a_line_that_ends_by_itself_is_the_last_of_its_paragraph() {
    type Case = (
        &'static [&'static [&'static str]],
        &'static str,
        &'static [&'static [&'static str]],
    );
    let cases: [Case; 5] = [
        (
            &[&["ONE TWO THREE FOUR", "FIVE SIX SEVEN"]],
            "ONE\n12-34 TWO THREE FOUR FIVE SIX SEVEN",
            &[&["ONE"], &["12-34 TWO THREE", "FOUR FIVE SIX", "SEVEN"]],
        ),
        // A line that ends where it is full goes on.
        (
            &[&["ONE TWO THREE FOUR", "FIVE SIX SEVEN"]],
            "ONE TWO THREE FOUR 12-34 FIVE SIX SEVEN",
            &[&["ONE TWO THREE FOUR", "12-34 FIVE SIX", "SEVEN"]],
        ),
        (
            &[
                &["ONE TWO"],
                &["12-34 THREE FOUR FIVE", "SIX SEVEN EIGHT NINE"],
            ],
            "ONE TWO 12-34 THREE or FIVE SIX SEVEN EIGHT NINE",
            &[
                &["ONE TWO"],
                &["12-34 THREE or FIVE", "SIX SEVEN EIGHT NINE"],
            ],
        ),
        (
            &[
                &["ONE TWO"],
                &["12-34 THREE FOUR FIVE", "SIX SEVEN EIGHT NINE"],
            ],
            "ONE too 12-34 THREE FOUR FIVE SIX SEVEN EIGHT NINE",
            &[
                &["ONE too"],
                &["12-34 THREE FOUR FIVE", "SIX SEVEN EIGHT NINE"],
            ],
        ),
        // The word it ended in is gone, and the next still begins a line.
        (
            &[
                &["ONE TWO"],
                &["12-34 THREE FOUR FIVE", "SIX SEVEN EIGHT NINE"],
            ],
            "ONE 12-34 THREE FOUR FIVE SIX SEVEN EIGHT 9",
            &[&["ONE"], &["12-34 THREE FOUR FIVE", "SIX SEVEN EIGHT 9"]],
        ),
    ];
    let has = |paragraphs: &[&[&str]]| {
        let paragraphs = paragraphs.iter().flat_map(|lines| {
            let lines: Vec<String> = lines.iter().map(|line| arabic(line)).collect();
            let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
            as_uax_9_has(&lines, RightToLeft)
        });
        paragraphs.collect::<Vec<String>>()
    };
    for (was, text, is) in cases {
        let document = document(text, |page| {
            let tag = Tag::new(b"P").writing_mode(LayoutWritingMode::RlTb);
            page.tagged_with(&tag, |page| {
                let mut y = 300.0;
                for lines in was {
                    let lines: Vec<String> = lines.iter().map(|line| arabic(line)).collect();
                    let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
                    set(page, y, &lines, RightToLeft);
                    y -= 12.0 * lines.len() as f64;
                }
            });
        });
        assert_eq!(drawn(&document), has(was), "{text}");
        let edited = reworded(text, &document, &[(0, &arabic(text))]);
        assert_eq!(drawn(&edited), has(is), "{text}");
        let page = read(&edited.editor(), 0).expect("the page reads");
        let said = page.paragraphs()[0].text.replace('\n', " ");
        assert_eq!(said, arabic(&text.replace('\n', " ")), "{text}");
    }
}

/// A paragraph goes on the way it went while most of what says so stays, whatever else its
/// new text holds; as its element says; and as the letters of a text do that takes the place
/// of all of it. Its lines are flush with the side they were.
#[test]
fn a_new_text_goes_its_own_way() {
    let latin = &[
        "the house stands on a hill over",
        "the town, near to a river.",
    ][..];
    let turned = &[
        "THE HOUSE STANDS ON A HILL OVER",
        "THE TOWN, NEAR TO A RIVER.",
    ][..];
    let (from_the_left, from_the_right) =
        (Some(LayoutWritingMode::LrTb), Some(LayoutWritingMode::RlTb));
    type Case = (
        &'static [&'static str],
        BaseDirection,
        Option<LayoutWritingMode>,
        &'static [&'static str],
        BaseDirection,
    );
    let cases: [Case; 9] = [
        (latin, LeftToRight, None, turned, RightToLeft),
        (turned, RightToLeft, None, latin, LeftToRight),
        // Said in the other script, a name of its own staying in both.
        (
            &["a pdf reader that opens files", "of its own, and others."],
            LeftToRight,
            None,
            &["THIS pdf READS FILES THAT IT", "MADE ITSELF, AND OTHERS."],
            RightToLeft,
        ),
        // A quotation longer than what it is quoted in, and a name.
        (
            &["the word is what he said there", "to them."],
            LeftToRight,
            None,
            &[
                "the word IS NOT WHAT THEY WERE",
                "USED TO HEAR ABOUT IT OR THEM",
                "is what he said there to them.",
            ],
            LeftToRight,
        ),
        (
            &["THE FILE report WAS SAVED NOW,", "AS ASKED."],
            RightToLeft,
            None,
            &[
                "THE FILE report of all that is",
                "known about the house WAS",
                "SAVED NOW, AS ASKED.",
            ],
            RightToLeft,
        ),
        // Nothing that goes from the right is left of it.
        (
            &["THE FILE report of the house,", "is OLD."],
            RightToLeft,
            None,
            &["report of the house is, well,", "old."],
            LeftToRight,
        ),
        (latin, LeftToRight, from_the_left, turned, LeftToRight),
        (latin, LeftToRight, from_the_right, turned, RightToLeft),
        (turned, RightToLeft, from_the_right, latin, LeftToRight),
    ];
    for (was, went, mode, is, goes) in cases {
        let [was, is] = [was, is].map(|lines| {
            let lines = lines.iter().map(|line| hebrew(line));
            lines.collect::<Vec<String>>()
        });
        let [was, is] = [&was, &is].map(|lines| {
            let lines = lines.iter().map(|line| &**line);
            lines.collect::<Vec<&str>>()
        });
        for side in [Alignment::Left, Alignment::Right] {
            let label = format!("{was:?} held to the {side:?}, given {is:?}");
            let document = document(&label, |page| {
                let tag = Tag::new(b"P");
                let tag = match mode {
                    Some(mode) => tag.writing_mode(mode),
                    None => tag,
                };
                page.tagged_with(&tag, |page| {
                    for (at, line) in lines_as_drawn(&was, went).iter().enumerate() {
                        let x = match side {
                            Alignment::Left => 60.0,
                            _ => 260.0 - WIDE * line.len() as f64,
                        };
                        show(page, (x, 300.0 - 12.0 * at as f64), line);
                    }
                });
            });
            let edited = reworded(&label, &document, &[(0, &is.join(" "))]);
            assert_eq!(drawn(&edited), as_uax_9_has(&is, goes), "{label}");
            let mut held: Vec<(f64, [f64; 2])> = Vec::new();
            for glyph in seen(&edited, 0) {
                let (x, y) = glyph.at;
                match held.last_mut().filter(|(on, _)| (on - y).abs() < 0.01) {
                    Some((_, [from, to])) => (*from, *to) = (from.min(x), to.max(x + WIDE)),
                    None => held.push((y, [x, x + WIDE])),
                }
            }
            for (_, [from, to]) in held {
                let off = match side {
                    Alignment::Left => from - 60.0,
                    _ => to - 260.0,
                };
                assert!(off.abs() < 1e-3, "{label}: from {from} to {to}");
            }
        }
    }
}

/// **A paragraph of Hebrew with numbers and Latin words in it, or of Arabic with numbers, is
/// shown as the text it is given is typeset**: its letters joined as the shaper joins them,
/// each line in the order UAX #9 has and from the right, inside its box. Given its first text
/// again it shows that.
#[test]
fn joined_letters_are_laid_out_from_the_right() {
    let was = "THE HOUSE STANDS ON A HILL OVER THE TOWN, AND THE RIVER GOES BY IT ON THREE OF \
               ITS SIDES. IN 1987 A WING WAS PUT TO IT BY smith brothers, AND NOTHING OF IT HAS \
               CHANGED SINCE.";
    let is = "THE OLD HOUSE STANDS ON A HILL OVER THE TOWN, AND THE RIVER GOES BY IT. IN 2019 \
              ANOTHER WING WAS PUT TO IT BY smith and sons, OF WHOM 2 ARE LEFT, AND IT IS OPEN \
              24 HOURS.";
    let scripts = [
        ("Hebrew", hebrew(was), hebrew(is)),
        (
            "Arabic",
            arabic(&was.to_uppercase()),
            arabic(&is.to_uppercase()),
        ),
    ];
    for (label, was, is) in scripts {
        let mut document = typeset(label, &broken(&was, 200.0));
        let mut measure = box_of(label, &document, &was);
        for text in [&is, &was] {
            let lines = broken(text, measure);
            document = reworded(label, &document, &[(0, text)]);
            is_typeset(label, &document, &lines);
            let wide = box_of(label, &document, text);
            assert!(lines.len() <= 5 && wide < measure + 1e-3, "{label}");
            measure = wide;
        }
    }
}

/// How wide the one paragraph of `document` is, which reads as `text` from right to left.
#[track_caller]
fn box_of(label: &str, document: &Document, text: &str) -> f64 {
    let page = read(&document.editor(), 0).expect("the page reads");
    let [paragraph] = page.paragraphs() else {
        panic!("{label}: one paragraph");
    };
    assert_eq!((&*paragraph.text, paragraph.rtl), (text, true), "{label}");
    assert!(paragraph.element.is_some(), "{label}");
    let (from, _, to, _) = paragraph.area.bounds();
    to - from
}

/// Asserts that `document` shows what [`typeset`] does of `lines`, each glyph of it where
/// that has it.
#[track_caller]
fn is_typeset(label: &str, document: &Document, lines: &[String]) {
    let (is, set) = (inked(document), inked(&typeset(label, lines)));
    assert_eq!(is.len(), set.len(), "{label}: {lines:?}");
    for (is, set) in is.iter().zip(&set) {
        let near = |a: f64, b: f64| (a - b).abs() < 0.05;
        let ((font, code, (x, y)), (as_font, as_code, (to, up))) = (is, set);
        let there = near(*x, *to) && near(*y, *up);
        let same = (font, code) == (as_font, as_code);
        assert!(there && same, "{label}: {is:?} is not {set:?}");
    }
}

/// Every glyph `document`'s first page shows but its white space: its font, its code and
/// where it stands, from the top down and from left to right.
fn inked(document: &Document) -> Vec<(Vec<u8>, u32, (f64, f64))> {
    let page = read(&document.editor(), 0).expect("the page reads");
    let mut out = Vec::new();
    for (_, object) in page.walk() {
        let ObjectKind::Text(run) = &object.kind else {
            continue;
        };
        let font = run.font.name.clone().unwrap_or_default();
        let blank = |text: &str| !text.is_empty() && text.trim().is_empty();
        let shown = run.glyphs.iter().filter(|glyph| !blank(&glyph.text));
        out.extend(shown.map(|glyph| (font.clone(), glyph.code, glyph.quad.ll)));
    }
    let place = |(x, y): (f64, f64)| ((-y * 100.0).round(), (x * 100.0).round());
    let before = |a: (f64, f64), b: (f64, f64)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1));
    out.sort_by(|(_, _, a), (_, _, b)| before(place(*a), place(*b)));
    out
}

/// White space a line's sequence states and none of its glyphs shows (14.9.4) is of the
/// line's text, and leaves what stands on either side of it where it is.
#[test]
fn white_space_no_glyph_shows_moves_nothing() {
    let shown = hebrew("ONE TWO THREE");
    for says in ["ONE  TWO THREE", "ONE \u{2003} TWO THREE"].map(hebrew) {
        let label = format!("{says:?}");
        let document = document(&label, |page| {
            page.tagged(b"P", |page| {
                page.begin_stated(&says);
                set(page, 300.0, &[&shown], RightToLeft);
                page.end_stated();
            });
        });
        let page = read(&document.editor(), 0).expect("the page reads");
        let line = &page.paragraphs()[0].lines[0];
        let said: String = line.runs.iter().map(|run| &*run.text).collect();
        assert_eq!((&*line.text, &*said), (&*says, &*says));

        let text = says.replace(&hebrew("THREE"), &hebrew("FOUR"));
        let edited = reworded(&label, &document, &[(0, &text)]);
        // Each letter and where it stands, from the right.
        let stands = |document: &Document| {
            let mut glyphs = seen(document, 0);
            glyphs.sort_by(|a, b| b.at.0.total_cmp(&a.at.0));
            let glyphs = glyphs.into_iter().map(|glyph| (glyph.text, glyph.at.0));
            glyphs.collect::<Vec<(String, f64)>>()
        };
        let mut is = stands(&document);
        is.truncate("ONETWO".len());
        let four = hebrew("FOUR");
        let four = four.chars().zip(1..).map(|(c, place)| {
            let x = 260.0 - WIDE * ("ONE TWO ".len() + place) as f64;
            (c.to_string(), x)
        });
        is.extend(four);
        assert_eq!(stands(&edited), is, "{label}");
    }
}

/// The lines of a justified paragraph that goes from right to left are filled as any are, and
/// the last of them is held to the right.
#[test]
fn lines_are_filled_from_the_right() {
    // Each word by itself, with the space after it, and as far from the next as fills the
    // line up to 60.
    let filled = |page: &mut PageBuilder, lines: &[&str]| {
        for (at, line) in lines.iter().enumerate() {
            let words: Vec<&str> = line.split(' ').collect();
            let wide = WIDE * line.len() as f64;
            let each = match at + 1 < lines.len() {
                true => (200.0 - wide) / (words.len() - 1) as f64,
                false => 0.0,
            };
            let mut x = 260.0;
            for (place, word) in words.iter().enumerate() {
                let is_last = place + 1 == words.len();
                let word = hebrew(word) + if is_last { "" } else { " " };
                let shown = &lines_as_drawn(&[&word], RightToLeft)[0];
                x -= WIDE * shown.len() as f64;
                show(page, (x, 300.0 - 12.0 * at as f64), shown);
                x -= each;
            }
        }
    };
    let was = [
        "THE HOUSE STANDS ON A HILL OVER THE",
        "TOWN, AND THE RIVER GOES BY IT ON 3 OF",
        "ITS SIDES, as WE KNOW FROM lately DRAWN",
        "MAPS.",
    ];
    let is = [
        "THE OLD HOUSE STANDS ON A HILL OVER THE",
        "TOWN, AND THE RIVER GOES BY IT ON 2 OF",
        "ITS SIDES, or SO WE KNOW FROM lately",
        "DRAWN MAPS.",
    ];
    let document = document("a filled paragraph", |page| {
        page.tagged(b"P", |page| filled(page, &was));
    });
    let page = read(&document.editor(), 0).expect("the page reads");
    let paragraph = &page.paragraphs()[0];
    assert_eq!(paragraph.text, hebrew(&was.join(" ")));
    assert_eq!(paragraph.alignment, Alignment::Justify);
    let edited = given(
        "a filled paragraph",
        &document,
        &hebrew(&is.join(" ")),
        RightToLeft,
    );
    let is = is.map(hebrew);
    let is: Vec<&str> = is.iter().map(|line| &**line).collect();
    assert_eq!(drawn(&edited), as_uax_9_has(&is, RightToLeft));
    let page = read(&edited.editor(), 0).expect("the page reads");
    let ends = page.paragraphs()[0].lines.iter().map(|line| {
        let (from, _, to, _) = line.area.bounds();
        [from, to].map(|at| (at * 1e3).round() / 1e3)
    });
    let last = 260.0 - WIDE * is[3].chars().count() as f64;
    let filled = [[60.0, 260.0]; 3];
    let last = [[last, 260.0]];
    assert_eq!(ends.collect::<Vec<_>>(), [&filled[..], &last].concat());
}

/// Numbers that follow from each other as if by chance.
struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % end
    }

    /// A word of a paragraph that goes `way`, after `before` and in front of `after`, that
    /// draws a line no other text would be drawn as: no number beside a word that goes the
    /// other way than the paragraph, and nothing that goes neither way at an end of one, on
    /// one line or on two.
    fn word(&mut self, way: BaseDirection, before: Option<&str>, after: Option<&str>) -> String {
        const WORDS: [&str; 24] = [
            "A",
            "OF",
            "THE",
            "WORD",
            "LINES",
            "NAME:",
            "(THAT)",
            "ANOTHER,",
            "END.",
            "KNOWN",
            "PARAGRAPH",
            "QUITE",
            "a",
            "of",
            "the",
            "word",
            "lines",
            "name:",
            "(that)",
            "another,",
            "well-known",
            "hyphen\u{AD}ated",
            "42",
            "3.14",
        ];
        let is_number = |word: &str| word.starts_with(|c: char| c.is_ascii_digit());
        let is_other = |word: &str| {
            let is_latin = word.contains(|c: char| c.is_ascii_alphabetic());
            !is_number(word) && is_latin == (way == RightToLeft)
        };
        loop {
            let word = hebrew(WORDS[self.below(WORDS.len())]);
            let beside = [before, after].into_iter().flatten();
            let mut beside = beside.filter(|other| {
                let either = |a: &str, b: &str| is_number(a) && (is_number(b) || is_other(b));
                either(&word, other) || either(other, &word)
            });
            let is_open = is_other(&word) && word.contains([',', '.', ':', ')', '-', '\u{AD}']);
            if beside.next().is_none() && !is_open {
                return word;
            }
        }
    }
}

/// **Whatever a paragraph of both directions says, what is changed of it reads back** as a
/// text that goes the way it does, and is drawn inside its box.
#[test]
fn any_change_of_words_of_both_directions_reads_back() {
    for seed in 0..96 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let way = [RightToLeft, LeftToRight][chance.below(2)];
        let mode = match way {
            RightToLeft => LayoutWritingMode::RlTb,
            _ => LayoutWritingMode::LrTb,
        };
        let mut words: Vec<String> = Vec::new();
        for _ in 0..3 + chance.below(30) {
            let last = words.last().map(|word| &**word);
            let word = chance.word(way, last, None);
            words.push(word.replace('\u{AD}', ""));
        }
        let most = [18, 26, 40][chance.below(3)];
        let mut lines: Vec<String> = Vec::new();
        for word in &words {
            let long = |line: &str| line.chars().count() + 1 + word.chars().count();
            match lines.last_mut().filter(|line| long(line) <= most) {
                Some(line) => *line += &format!(" {word}"),
                None => lines.push(word.clone()),
            }
        }
        let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
        let label = format!("{seed}: {lines:?}");
        let document = document(&label, |page| {
            let tag = Tag::new(b"P").writing_mode(mode);
            page.tagged_with(&tag, |page| set(page, 380.0, &lines, way));
        });
        let page = read(&document.editor(), 0).expect("the page reads");
        let (x0, _, x1, _) = page.paragraphs()[0].area.bounds();
        assert_eq!(page.paragraphs()[0].text, words.join(" "), "{label}");
        for _ in 0..1 + chance.below(4) {
            let at = chance.below(words.len());
            let kept = usize::from(chance.below(2) == 0);
            let (before, after) = (at.checked_sub(1), at + 1 - kept);
            let before = before.map(|before| words[before].clone());
            let after = words.get(after).cloned();
            let word = chance.word(way, before.as_deref(), after.as_deref());
            match kept {
                0 => words[at] = word,
                _ => words.insert(at, word),
            }
        }
        let text = words.join(" ");
        let edited = reworded(&format!("{label} given {text:?}"), &document, &[(0, &text)]);
        let page = read(&edited.editor(), 0).expect("the page reads");
        let [paragraph] = page.paragraphs() else {
            panic!("{label}: one paragraph");
        };
        // A hyphen a line ends in reads as one that is there for that alone.
        let plain = |text: &str| text.replace(['\u{AD}', '-'], "");
        assert_eq!(plain(&paragraph.text), plain(&text), "{label}");
        for line in &paragraph.lines {
            let (from, _, to, _) = line.area.bounds();
            let inside = from > x0 - 1e-3 && to < x1 + 1e-3;
            let is_word = !line.text.trim().contains(' ');
            assert!(inside || is_word, "{label}: {line:?}");
        }
    }
}
