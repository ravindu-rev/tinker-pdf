//! Paragraphs that go from right to left, and those whose lines hold text of both
//! directions, read and edited (`docs/design/text-editing.md`, "The directions").

use std::ops::Range;
use std::sync::LazyLock;

use tinker_pdf::page_objects::{
    edit_paragraphs, read, EditError, ObjectKind, PageObjects, Paragraph, ParagraphEdit,
};
use tinker_pdf::shaping::{write_run, Run};
use tinker_pdf::{
    Alignment, Document, DocumentBuilder, DocumentEditor, Glyph, LayoutWritingMode, PageBuilder,
    Tag, WriteOptions,
};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Dict, Name, Object};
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
use text_edit_support::{over_boxes, reworded, reworded_if_it_fits, saved, seen, text, SANS};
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

/// Whether `text` has a letter of the Hebrew ones.
fn is_turned(text: &str) -> bool {
    text.contains(|c| ('\u{5D0}'..='\u{5EA}').contains(&c))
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
/// number is drawn as what is on the line before it has it. Where some say the one and some
/// the other they are of the side they are flush with, whichever more of them say.
#[test]
fn a_line_is_read_as_its_paragraph_goes() {
    type Case = (BaseDirection, fn(&str) -> String, &'static [&'static str]);
    let cases: [Case; 12] = [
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
        (
            RightToLeft,
            hebrew,
            &["one TWO three", "four SEVEN", "six FIVE eight"],
        ),
        (
            LeftToRight,
            hebrew,
            &["ONE two THREE", "FOUR five", "SIX seven EIGHT"],
        ),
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

/// **A mark is read with the word it is of**, on whichever side of that the line before or
/// the one after has it drawn: no line begins in the comma or the bracket that ends a word
/// or in the hyphen it is parted by, and none ends in the bracket another begins with. The
/// space a line ends in is read there as well.
#[test]
fn a_mark_is_read_with_its_word() {
    let cases: [(BaseDirection, &[&str]); 13] = [
        (RightToLeft, &["ONE TWO another,", "that goes THREE"]),
        (RightToLeft, &["ONE TWO that.", "it goes on THREE"]),
        (RightToLeft, &["ONE TWO that", "(such) lines THREE"]),
        (RightToLeft, &["ONE (two)", "three FOUR"]),
        (RightToLeft, &["ONE two", "(three) four, FIVE", "SIX"]),
        (LeftToRight, &["one two ANOTHER,", "THAT GOES three"]),
        (LeftToRight, &["one two THAT", "(SUCH) LINES three"]),
        (LeftToRight, &["one (TWO)", "THREE four"]),
        (RightToLeft, &["ONE such well-", "known lines TWO"]),
        (LeftToRight, &["one SUCH WELL-", "KNOWN LINES two"]),
        (RightToLeft, &["ONE of ", "that, those, ", "these TWO"]),
        (LeftToRight, &["one OF ", "THAT, THOSE, ", "THESE two"]),
        // As it is of two words on one line.
        (
            RightToLeft,
            &["ONE another, that TWO", "THREE (four) five SIX"],
        ),
    ];
    for (way, shown) in cases {
        let shown: Vec<String> = shown.iter().map(|line| hebrew(line)).collect();
        let shown: Vec<&str> = shown.iter().map(|line| &**line).collect();
        let mode = match way {
            RightToLeft => LayoutWritingMode::RlTb,
            _ => LayoutWritingMode::LrTb,
        };
        let page = page("marks at the ends of words", |page| {
            let tag = Tag::new(b"P").writing_mode(mode);
            page.tagged_with(&tag, |page| set(page, 300.0, &shown, way));
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph of {shown:?}");
        };
        assert_eq!(lines(paragraph), shown, "{way:?}");
    }
}

/// **The space a line ends in is outside of its box**, whether what a sequence states for
/// the line has it or not, and where that is not told apart glyph by glyph: the mark at its
/// end is drawn as the next line has it.
#[test]
fn a_line_ends_before_its_last_space() {
    let cases = [
        (RightToLeft, ["ONE lines name: ", "another TWO"]),
        (LeftToRight, ["one LINES NAME: ", "ANOTHER two"]),
    ];
    for (way, shown) in cases {
        let shown = shown.map(hebrew);
        let shown = [&*shown[0], &*shown[1]];
        for said in [shown[0], shown[0].trim_end()] {
            let page = page("a line that states its text", |page| {
                page.tagged(b"P", |page| {
                    let drawn = lines_as_drawn(&shown, way);
                    for (at, line) in drawn.iter().enumerate() {
                        let from = match way {
                            RightToLeft => 260.0 - WIDE * line.len() as f64,
                            _ => 60.0,
                        };
                        if at == 0 {
                            page.begin_stated(said);
                        }
                        show(page, (from, 300.0 - 12.0 * at as f64), line);
                        if at == 0 {
                            page.end_stated();
                        }
                    }
                });
            });
            let [paragraph] = page.paragraphs() else {
                panic!("one paragraph");
            };
            assert_eq!(lines(paragraph), [said, shown[1]], "{way:?}");
            let wide = WIDE * shown[0].trim_end().chars().count() as f64;
            let (from, _, to, _) = paragraph.lines[0].area.bounds();
            let stands = match way {
                RightToLeft => (260.0 - wide, 260.0),
                _ => (60.0, 60.0 + wide),
            };
            let off = (from - stands.0).abs().max((to - stands.1).abs());
            assert!(off < 1e-6, "{way:?} {said:?}: {from} to {to}");
        }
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

/// **A word of one script in a text of another is shown in the font the paragraph has for
/// that**, with no face at hand: its letters joined as the font's program joins them.
#[test]
fn a_word_of_another_script_is_in_the_font_there_is_for_it() {
    let text = |last: &str| {
        arabic(&format!(
            "THE HOUSE OF smith STANDS ON A HILL OVER THE TOWN, AND THE RIVER GOES BY IT ON \
             THREE OF ITS SIDES. NOTHING OF IT HAS CHANGED SINCE IT CAME TO {last}"
        ))
    };
    for (was, is) in [("jones", "ANNA"), ("ANNA", "jones")] {
        let label = format!("{was} is {is}");
        let document = typeset(&label, &broken(&text(was), 200.0));
        let measure = box_of(&label, &document, &text(was)) + 1e-6;
        let edited = reworded(&label, &document, &[(0, &text(is))]);
        is_typeset(&label, &edited, &broken(&text(is), measure));
        assert!(box_of(&label, &edited, &text(is)) <= measure, "{label}");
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

/// The exit criterion of ED-02.11: **a paragraph of Hebrew or of Arabic, with numbers and
/// Latin words in it, is extracted as the text it is given**, line for line in the order of
/// that, and is drawn inside its box. Given its first text again it is extracted as that.
#[test]
fn right_to_left_paragraphs_edit() {
    let was = "THE HOUSE STANDS ON A HILL OVER THE TOWN, AND THE RIVER GOES BY IT ON THREE OF \
               ITS SIDES. IN 1987 A WING WAS PUT TO IT BY smith brothers, AND NOTHING OF IT HAS \
               CHANGED SINCE.";
    let is = "THE OLD HOUSE STANDS ON A HILL OVER THE TOWN, AND THE RIVER GOES BY IT. IN 2019 \
              ANOTHER WING WAS PUT TO IT BY smith and sons, OF WHOM 2 ARE LEFT, AND IT IS OPEN \
              24 HOURS.";
    for (label, script) in [("Hebrew", hebrew as fn(&str) -> String), ("Arabic", arabic)] {
        let (was, is) = (script(was), script(is));
        let mut document = typeset(label, &broken(&was, 200.0));
        let page = read(&document.editor(), 0).expect("the page reads");
        let (x0, y0, x1, y1) = page.paragraphs()[0].area.bounds();
        for says in [&is, &was] {
            document = reworded(label, &document, &[(0, says)]);
            let page = read(&document.editor(), 0).expect("the page reads");
            let [paragraph] = page.paragraphs() else {
                panic!("{label}: one paragraph");
            };
            assert_eq!(
                (&*paragraph.text, paragraph.rtl),
                (&**says, true),
                "{label}"
            );
            let extracted = text(&document, 0);
            let extracted: Vec<&str> = extracted.lines().map(str::trim_end).collect();
            assert_eq!(extracted.join(" "), **says, "{label}");
            let said: Vec<&str> = lines(paragraph).into_iter().map(str::trim_end).collect();
            assert_eq!(extracted, said, "{label}");
            for glyph in seen(&document, 0) {
                let ((from, y), (to, _)) = (glyph.at, glyph.to);
                let along = from > x0 - 1e-3 && to < x1 + 1e-3;
                assert!(along && y > y0 - 1e-3 && y < y1, "{label}: {glyph:?}");
            }
        }
    }
}

/// **A paragraph that goes from right to left is named by what it says**, in the order it is
/// read, over the end of a line as well, and not by the order its glyphs are drawn in.
#[test]
fn a_right_to_left_paragraph_is_named_by_what_it_says() {
    let was = hebrew("THE HOUSE STANDS ON A HILL OVER THE TOWN, AND smith brothers BUILT IT.");
    let is = was.replace(&hebrew("HILL"), &hebrew("ROCK"));
    let drawn_on = broken(&was, 200.0);
    assert!(drawn_on.len() > 1);
    let document = typeset("named by what it says", &drawn_on);
    let page = read(&document.editor(), 0).expect("the page reads");
    let given = |edit: ParagraphEdit| {
        let mut editor = document.editor();
        let edited = edit_paragraphs(&mut editor, &page, &[edit], &[]);
        edited.map(|_| editor.save(&WriteOptions::default()))
    };
    let expected = given(ParagraphEdit::new(0, &*is)).expect("it is given another text");
    let ends_and_begins = {
        let last = drawn_on[0].split_whitespace().next_back();
        let first = drawn_on[1].split_whitespace().next();
        format!("{} {}", last.expect("a word"), first.expect("a word"))
    };
    for held in [&hebrew("AND smith brothers BUILT"), &*ends_and_begins, &was] {
        let made = given(ParagraphEdit::holding(held, &*is)).expect("the paragraph holds it");
        assert!(made == expected, "{held}");
    }
    let turned: String = hebrew("HOUSE STANDS").chars().rev().collect();
    let refused = given(ParagraphEdit::holding(&*turned, &*is));
    let paragraphs = Vec::new();
    let holding = turned;
    assert_eq!(
        refused,
        Err(EditError::NotOneParagraph {
            holding,
            paragraphs
        })
    );
}

/// Characters drawn as one run, and where that begins.
type Drawn = ((f64, f64), Vec<(char, String)>);

/// How the lines of a paragraph are drawn.
#[derive(Clone, Copy, Debug, Default)]
struct Drawing {
    /// Whether an element claims it, by a sequence of its own for each run, and whether that
    /// says which way the paragraph goes.
    is_tagged: bool,
    is_apart: bool,
    is_declared: bool,
    /// Whether the words of a line are runs of their own, and the one at its right is drawn
    /// first.
    in_words: bool,
    from_the_right: bool,
    /// Whether each run is drawn inside a clip of its own, and is of another grey than the
    /// one before it.
    is_clipped: bool,
    is_grey: bool,
}

impl Drawing {
    /// Draws `lines` on `page`, those of a paragraph that goes `way`, as [`set`] does.
    fn set(self, page: &mut PageBuilder, y: f64, lines: &[&str], way: BaseDirection) {
        let mut runs: Vec<Drawn> = Vec::new();
        for (at, line) in lines_as_drawn(lines, way).into_iter().enumerate() {
            let y = y - 12.0 * at as f64;
            let mut x = match way {
                RightToLeft => 260.0 - WIDE * line.len() as f64,
                _ => 60.0,
            };
            let ends = |part: &(char, String)| self.in_words && part.1 == " ";
            let mut words = line.split_inclusive(ends).map(|word| {
                let at = (x, y);
                x += WIDE * word.len() as f64;
                (at, word.to_vec())
            });
            let mut words = words.by_ref().collect::<Vec<_>>();
            if self.from_the_right {
                words.reverse();
            }
            runs.append(&mut words);
        }
        let draw = |page: &mut PageBuilder, runs: &[Drawn], first| {
            for ((at, run), place) in runs.iter().zip(first..) {
                if self.is_clipped {
                    page.raw(b"q 40 20 300 380 re W n");
                }
                if self.is_grey {
                    page.raw([&b"0 g"[..], b"0.4 g", b"0.7 g"][place % 3]);
                }
                show(page, *at, run);
                if self.is_clipped {
                    page.raw(b"Q");
                }
            }
        };
        let tag = Tag::new(b"P");
        let tag = match (self.is_declared, way) {
            (false, _) => tag,
            (true, RightToLeft) => tag.writing_mode(LayoutWritingMode::RlTb),
            (true, _) => tag.writing_mode(LayoutWritingMode::LrTb),
        };
        match (self.is_tagged, self.is_apart) {
            (false, _) => draw(page, &runs, 0),
            (true, false) => page.tagged_with(&tag, |page| draw(page, &runs, 0)),
            (true, true) => {
                for (at, run) in runs.chunks(1).enumerate() {
                    let tag = tag.clone().keyed(1, at as u64);
                    page.tagged_with(&tag, |page| draw(page, run, at));
                }
            }
        }
    }
}

/// The lines `document`'s first page is extracted as, without the white space at either end
/// of one.
fn extracted(document: &Document) -> Vec<String> {
    let text = text(document, 0);
    text.lines().map(|line| line.trim().to_owned()).collect()
}

/// `lines` as one text, a word that is parted by a hyphen at the end of one whole.
fn joined<'l>(lines: impl IntoIterator<Item = &'l str>) -> String {
    let mut out = String::new();
    for line in lines {
        if !out.is_empty() && !out.ends_with(['-', '\u{AD}']) {
            out.push(' ');
        }
        out.push_str(line);
    }
    out.replace('\u{AD}', "")
}

/// The words of a paragraph from the right to the left, drawn a line after another from the
/// left, each word a run and none of two the same.
const DRAWN: Drawing = Drawing {
    is_tagged: true,
    is_apart: false,
    is_declared: false,
    in_words: true,
    from_the_right: false,
    is_clipped: false,
    is_grey: false,
};

/// `lines` of Hebrew.
fn of_hebrew(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| hebrew(line)).collect()
}

/// `document` with `lines` for the text of its first paragraph, which it is then extracted
/// as, one after another.
#[track_caller]
fn extracted_as(label: &str, document: &Document, lines: &[String]) -> Document {
    let edited = reworded(label, document, &[(0, &lines.join(" "))]);
    assert_eq!(extracted(&edited), lines, "{label}");
    edited
}

/// The letters of `document`'s first page as they stand, line for line and from the left, and
/// the light each is of.
fn lights(document: &Document) -> Vec<(String, u8)> {
    let page = read(&document.editor(), 0).expect("the page reads");
    let mut out: Vec<((f64, f64), String, u8)> = Vec::new();
    for (_, object) in page.walk() {
        if let ObjectKind::Text(run) = &object.kind {
            let glyphs = run.glyphs.iter();
            let glyphs = glyphs.filter(|glyph| !glyph.text.trim().is_empty());
            let [light, ..] = object.fill.light;
            out.extend(glyphs.map(|glyph| {
                let (x, y) = glyph.quad.ll;
                ((-y.round(), x), glyph.text.clone(), light)
            }));
        }
    }
    out.sort_by(|(a, ..), (b, ..)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    out.into_iter()
        .map(|(_, text, light)| (text, light))
        .collect()
}

/// Holds each word of the lines `is`, which `edited` has, to the light it was of in
/// `document`, which had the lines `was`; a new one to one light, whichever that is.
#[track_caller]
fn keep_their_lights(
    label: &str,
    (document, was): (&Document, &[&str]),
    (edited, is): (&Document, &[String]),
) {
    let mut words = lights(document).into_iter();
    let mut of = Vec::new();
    for word in was.iter().flat_map(|line| line.split(' ').rev()) {
        let letters = words.by_ref().take(word.chars().count());
        of.push((word, letters.last().expect("a letter").1));
    }
    let mut words = lights(edited).into_iter();
    for word in is.iter().flat_map(|line| line.split(' ').rev()) {
        let own: Vec<(String, u8)> = words.by_ref().take(word.chars().count()).collect();
        let said: String = own.iter().rev().map(|(text, _)| &**text).collect();
        assert_eq!(said, word, "{label}");
        let light = of.iter().find(|(known, _)| *known == word);
        let light = light.map_or(own[0].1, |(_, light)| *light);
        assert!(own.iter().all(|(_, own)| *own == light), "{label}: {own:?}");
    }
}

/// **A line is drawn after the one before it, whichever run shows a word of it then**: one
/// that goes on another line is shown where that is drawn, and is of the colour it was. The
/// words are drawn from the left to the right here, so that a line of them that had one of
/// the line before it drawn with that would read in pieces.
#[test]
fn a_word_is_shown_where_its_line_is_drawn() {
    let was = of_hebrew(&["ONE TWO THREE FOUR", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&[
        "ONE ANOTHER TWO",
        "THREE FOUR FIVE",
        "SIX SEVEN EIGHT",
        "NINE TEN",
    ]);
    let was: Vec<&str> = was.iter().map(|line| &**line).collect();
    for from_the_right in [false, true] {
        for is_apart in [false, true] {
            let drawing = Drawing {
                from_the_right,
                is_apart,
                is_grey: true,
                ..DRAWN
            };
            let label = format!("{drawing:?}");
            let document = document(&label, |page| {
                drawing.set(page, 300.0, &was, RightToLeft);
            });
            let edited = extracted_as(&label, &document, &is);
            keep_their_lights(&label, (&document, &was), (&edited, &is));
        }
    }
}

/// **What is painted behind the words of a line stays behind them, and what is painted over
/// them over them**, whichever words those are now: here a box behind each line, drawn
/// before it, and one drawn over what the last line ends in.
#[test]
fn what_is_painted_with_a_line_stays_where_it_was() {
    let was = of_hebrew(&["ONE TWO THREE FOUR", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&[
        "ONE NEW TWO THREE",
        "FOUR FIVE SIX",
        "SEVEN EIGHT NINE",
        "TEN",
    ]);
    let was: Vec<&str> = was.iter().map(|line| &**line).collect();
    let document = document("lines on boxes", |page| {
        page.tagged(b"P", |page| {
            for (at, line) in lines_as_drawn(&was, RightToLeft).iter().enumerate() {
                let y = 300.0 - 12.0 * at as f64;
                page.raw(format!("0.9 g 60 {} 200 12 re f 0 g", y - 3.0).as_bytes());
                let mut x = 260.0 - WIDE * line.len() as f64;
                for (place, word) in line.split_inclusive(|part| part.1 == " ").enumerate() {
                    show(page, (x, y), word);
                    if (at, place) == (2, 0) {
                        page.raw(format!("1 g {x} {} 15 12 re f 0 g", y - 3.0).as_bytes());
                    }
                    x += WIDE * word.len() as f64;
                }
            }
        });
    });
    let edited = extracted_as("lines on boxes", &document, &is);
    for (document, covered) in [(&document, "TEN"), (&edited, "NI")] {
        let on = over_boxes(document);
        assert!(
            on.iter().all(|(own, _, is_over)| *is_over == (*own != 3)),
            "{on:?}"
        );
        let covered = hebrew(covered);
        let under = on.iter().filter(|(own, ..)| *own == 3);
        let under: String = under.map(|(_, text, _)| &**text).collect();
        assert_eq!(under.chars().rev().collect::<String>(), covered);
    }
}

/// The element that claims the first paragraph of `document`'s first page, as its dictionary
/// is with what `change` does.
#[track_caller]
fn with_element(
    label: &str,
    document: &Document,
    change: impl FnOnce(&DocumentEditor, &mut Dict),
) -> Document {
    let mut editor = document.editor();
    let page = read(&editor, 0).expect("the page reads");
    let element = page.paragraphs()[0].element.as_ref();
    let element = element.and_then(|element| element.reference);
    let element = element.expect("an element of its own");
    let Some(Object::Dict(mut own)) = editor.get(element) else {
        panic!("{label}: a dictionary");
    };
    change(&editor, &mut own);
    editor.put(element, Object::Dict(own));
    saved(label, &editor)
}

/// Its `/A`, written out.
fn attributes(document: &Document) -> Option<String> {
    let editor = document.editor();
    let page = read(&editor, 0).expect("the page reads");
    let element = page.paragraphs()[0].element.as_ref()?.reference?;
    let own = editor.get(element)?;
    let own = own.as_dict()?.get(editor.intern(b"A"))?;
    let mut out = Vec::new();
    write_object(&mut out, own, document.cos().names_table());
    Some(String::from_utf8(out).expect("text"))
}

/// **An element is made to say which way its text goes** (ISO 32000-2 14.8.5.4.2) where a
/// line of that would read the other way by itself, as one does that begins and ends in
/// words of the other direction: after all else the element says of its layout, and as the
/// revision of it that it is. One that says so already is left as it is, and so is one that
/// has other text go another way; the line states its own text then.
#[test]
fn an_element_is_made_to_say_which_way_its_text_goes() {
    // Each line is one run, so that nothing but what is said of it tells how it reads.
    let drawing = Drawing {
        in_words: false,
        ..DRAWN
    };
    let was = of_hebrew(&["ONE TWO THREE four", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&["one TWO THREE four", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let was: Vec<&str> = was.iter().map(|line| &**line).collect();
    let layout = |editor: &DocumentEditor, key: &[u8], value: &[u8]| {
        let mut own = Dict::default();
        own.insert(editor.intern(b"O"), Object::Name(editor.intern(b"Layout")));
        own.insert(editor.intern(key), Object::Name(editor.intern(value)));
        Object::Dict(own)
    };
    type Given = fn(&DocumentEditor, &mut Dict, &dyn Fn(&DocumentEditor, &[u8], &[u8]) -> Object);
    let cases: [(&str, Given, &str); 4] = [
        ("nothing", |_, _, _| {}, "<</O /Layout/WritingMode /RlTb>>"),
        (
            "an attribute",
            |editor, own, layout| {
                own.insert(editor.intern(b"A"), layout(editor, b"TextAlign", b"End"));
            },
            "[<</O /Layout/TextAlign /End>> <</O /Layout/WritingMode /RlTb>>]",
        ),
        (
            "attributes of a revision",
            |editor, own, layout| {
                let all = vec![layout(editor, b"TextAlign", b"End"), Object::Int(2)];
                own.insert(editor.intern(b"A"), Object::Array(all));
                own.insert(editor.intern(b"R"), Object::Int(2));
            },
            "[<</O /Layout/TextAlign /End>> 2 <</O /Layout/WritingMode /RlTb>> 2]",
        ),
        (
            "another direction",
            |editor, own, layout| {
                own.insert(editor.intern(b"A"), layout(editor, b"WritingMode", b"TbRl"));
            },
            "<</O /Layout/WritingMode /TbRl>>",
        ),
    ];
    for (label, change, has) in cases {
        let document = document(label, |page| drawing.set(page, 300.0, &was, RightToLeft));
        let document = with_element(label, &document, |editor, own| {
            change(editor, own, &layout);
        });
        let edited = extracted_as(label, &document, &is);
        assert_eq!(attributes(&edited).as_deref(), Some(has), "{label}");
        let states = read(&edited.editor(), 0).expect("the page reads");
        let states = states
            .scopes()
            .iter()
            .filter_map(|scope| scope.props.as_ref());
        let states = states.filter(|props| props.actual_text.is_some()).count();
        assert_eq!(states, usize::from(label == "another direction"), "{label}");
    }
}

/// The same of an element whose text is on two pages: it says so where all of it goes the
/// way it did, and is left as it is where what one page shows of it goes another way now.
#[test]
fn an_element_on_two_pages_says_what_holds_on_both() {
    let latin = ["one two three four", "five six seven", "eight nine ten"].map(str::to_owned);
    let turned = of_hebrew(&["ONE TWO THREE FOUR", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&["one TWO THREE four", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    for (was, way, has) in [
        (
            &turned[..],
            RightToLeft,
            Some("<</O /Layout/WritingMode /RlTb>>"),
        ),
        (&latin[..], LeftToRight, None),
    ] {
        let label = format!("{was:?}");
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_cid_font(b"F0", b"Letters", &LETTERS.truetype()));
        let lines: Vec<&str> = was.iter().map(|line| &**line).collect();
        for part in 0..2 {
            builder.add_page(400.0, 400.0, |page| {
                page.tagged_keyed(b"P", 1, part, |page| set(page, 300.0, &lines, way));
            });
        }
        let document = authored(&label, builder.finish());
        let edited = extracted_as(&label, &document, &is);
        assert_eq!(attributes(&edited).as_deref(), has, "{label}");
        assert_eq!(text(&edited, 1), text(&document, 1), "{label}");
    }
}

/// **A word stays in the element it is of**: one of a `Span` inside the paragraph is shown by
/// no other run, and where that is drawn before all else a reader has it there, by itself.
/// All the rest is drawn a line after another.
#[test]
fn a_word_stays_in_the_element_it_is_of() {
    let was = of_hebrew(&["ONE TWO THREE pdf", "FIFTH html SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&[
        "ONE NEW TWO THREE",
        "pdf FIFTH html",
        "SEVEN EIGHT NINE",
        "TEN",
    ]);
    let was: Vec<&str> = was.iter().map(|line| &**line).collect();
    let document = document("words of their own", |page| {
        page.tagged(b"P", |page| {
            for (at, line) in lines_as_drawn(&was, RightToLeft).iter().enumerate() {
                let y = 300.0 - 12.0 * at as f64;
                let mut x = 260.0 - WIDE * line.len() as f64;
                for word in line.split_inclusive(|part| part.1 == " ") {
                    match word.iter().any(|(c, _)| c.is_ascii_lowercase()) {
                        true => page.tagged(b"Span", |page| show(page, (x, y), word)),
                        false => show(page, (x, y), word),
                    }
                    x += WIDE * word.len() as f64;
                }
            }
        });
    });
    let edited = reworded("words of their own", &document, &[(0, &is.join(" "))]);
    let is: Vec<&str> = is.iter().map(|line| &**line).collect();
    assert_eq!(drawn(&edited), as_uax_9_has(&is, RightToLeft));
    let rest = is[1].strip_prefix("pdf ").expect("the word");
    assert_eq!(extracted(&edited), ["pdf", is[0], rest, is[2], is[3]]);
    for document in [&document, &edited] {
        let page = document.page(0).expect("the page");
        let nodes = page.structured_text().expect("a tree").nodes;
        let spans = nodes.iter().filter(|node| node.raw_type == "Span");
        let spans: Vec<&str> = spans.map(|node| node.text.trim()).collect();
        assert_eq!(spans, ["pdf", "html"]);
    }
}

/// The same of a word drawn in a state no operator sets: here the black a page begins with,
/// where its resources have `DeviceGray` stand for another space (8.6.5.6).
#[test]
fn a_state_no_operator_sets_stays_with_its_run() {
    let was = of_hebrew(&["ONE TWO THREE FOUR", "FIVE SIX SEVEN", "EIGHT NINE TEN"]);
    let is = of_hebrew(&[
        "ONE NEW TWO THREE",
        "FOUR FIVE SIX",
        "SEVEN EIGHT NINE",
        "TEN",
    ]);
    let was: Vec<&str> = was.iter().map(|line| &**line).collect();
    let document = document("a black nothing names", |page| {
        page.tagged(b"P", |page| {
            for (at, line) in lines_as_drawn(&was, RightToLeft).iter().enumerate() {
                let mut x = 260.0 - WIDE * line.len() as f64;
                for word in line.split_inclusive(|part| part.1 == " ") {
                    show(page, (x, 300.0 - 12.0 * at as f64), word);
                    page.raw(b"1 0 0 rg");
                    x += WIDE * word.len() as f64;
                }
            }
        });
    });
    let mut editor = document.editor();
    let page = editor.page_ref(0).expect("the page");
    let mut resources = editor.page_resources(page).expect("its resources");
    // Of which a tint of nothing is white.
    let numbers = |of: &[i64]| Object::Array(of.iter().map(|own| Object::Int(*own)).collect());
    let mut tint = Dict::default();
    for (key, value) in [
        (&b"FunctionType"[..], Object::Int(2)),
        (b"Domain", numbers(&[0, 1])),
        (b"C0", numbers(&[1, 1, 1])),
        (b"C1", numbers(&[1, 0, 0])),
        (b"N", Object::Int(1)),
    ] {
        tint.insert(editor.intern(key), value);
    }
    let names = [&b"Separation"[..], b"Spot", b"DeviceRGB"];
    let mut gray = names.map(|name| Object::Name(editor.intern(name))).to_vec();
    gray.push(Object::Dict(tint));
    let mut spaces = Dict::default();
    spaces.insert(editor.intern(b"DefaultGray"), Object::Array(gray));
    resources.insert(editor.intern(b"ColorSpace"), Object::Dict(spaces));
    let Some(Object::Dict(mut own)) = editor.get(page) else {
        panic!("a page");
    };
    own.insert(Name::RESOURCES, Object::Dict(resources));
    editor.put(page, Object::Dict(own));
    let document = saved("a black nothing names", &editor);

    let edited = reworded("a black nothing names", &document, &[(0, &is.join(" "))]);
    keep_their_lights("a black nothing names", (&document, &was), (&edited, &is));
    let [four, rest] = ["FOUR", "FIVE SIX"].map(hebrew);
    let read = [&four, &is[0], &rest, &is[2], &is[3]];
    assert_eq!(extracted(&edited), read.map(String::clone));
}

/// Numbers that follow from each other as if by chance.
struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % end
    }

    /// A word of a paragraph that goes `way`, after `before` and in front of `after`: no
    /// number beside a word that goes the other way than the paragraph, which draws a line
    /// another text would be drawn as, and where `is_plain` no brackets round one that does:
    /// one glyph draws an opening bracket there and a closing one elsewhere, and has the one
    /// text.
    fn word(
        &mut self,
        way: BaseDirection,
        is_plain: bool,
        (before, after): (Option<&str>, Option<&str>),
    ) -> String {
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
            let is_open = is_other(&word) && word.contains('(');
            if beside.next().is_none() && !(is_plain && is_open) {
                return word;
            }
        }
    }

    /// The words of a paragraph that goes `way`, each as [`Chance::word`] has it, and the
    /// lines they are drawn in.
    fn words(&mut self, way: BaseDirection, is_plain: bool) -> (Vec<String>, Vec<String>) {
        let mut words: Vec<String> = Vec::new();
        for _ in 0..3 + self.below(30) {
            let last = words.last().map(|word| &**word);
            let word = self.word(way, is_plain, (last, None));
            words.push(word.replace('\u{AD}', ""));
        }
        let most = [18, 26, 40][self.below(3)];
        let mut lines: Vec<String> = Vec::new();
        for word in &words {
            let long = |line: &str| line.chars().count() + 1 + word.chars().count();
            match lines.last_mut().filter(|line| long(line) <= most) {
                Some(line) => *line += &format!(" {word}"),
                None => lines.push(word.clone()),
            }
        }
        (words, lines)
    }

    /// The text of `words` once some of them are others, and others are put between them.
    fn text(&mut self, mut words: Vec<String>, way: BaseDirection, is_plain: bool) -> String {
        for _ in 0..1 + self.below(4) {
            let at = self.below(words.len());
            let kept = usize::from(self.below(2) == 0);
            let (before, after) = (at.checked_sub(1), at + 1 - kept);
            let before = before.map(|before| words[before].clone());
            let after = words.get(after).cloned();
            let word = self.word(way, is_plain, (before.as_deref(), after.as_deref()));
            match kept {
                0 => words[at] = word,
                _ => words.insert(at, word),
            }
        }
        words.join(" ")
    }
}

/// **Whatever a paragraph of both directions says, what is changed of it reads back** as a
/// text that goes the way it does, and is drawn inside its box.
#[test]
fn any_change_of_words_of_both_directions_reads_back() {
    let (mut made, mut refused) = (0, 0);
    for seed in 0..96 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let way = [RightToLeft, LeftToRight][chance.below(2)];
        let mode = match way {
            RightToLeft => LayoutWritingMode::RlTb,
            _ => LayoutWritingMode::LrTb,
        };
        let (words, lines) = chance.words(way, true);
        let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
        let label = format!("{seed}: {lines:?}");
        let document = document(&label, |page| {
            let tag = Tag::new(b"P").writing_mode(mode);
            page.tagged_with(&tag, |page| set(page, 380.0, &lines, way));
        });
        let (was, text) = (words.join(" "), chance.text(words, way, true));
        // What has no letter from the right reads from the left, marks and all.
        if ![&was, &text].iter().all(|text| is_turned(text)) {
            continue;
        }
        let page = read(&document.editor(), 0).expect("the page reads");
        let (x0, _, x1, _) = page.paragraphs()[0].area.bounds();
        assert_eq!(page.paragraphs()[0].text, was, "{label}");
        let label = format!("{label} given {text:?}");
        let Some(edited) = reworded_if_it_fits(&label, &document, &[(0, &text)]) else {
            refused += 1;
            continue;
        };
        made += 1;
        let page = read(&edited.editor(), 0).expect("the page reads");
        let [paragraph] = page.paragraphs() else {
            panic!("{label}: one paragraph");
        };
        // A hyphen a line ends in reads as one that is there for that alone.
        let plain = |text: &str| text.replace(['\u{AD}', '-'], "");
        assert_eq!(plain(&paragraph.text), plain(&text), "{label}");
        for line in &paragraph.lines {
            let (from, _, to, _) = line.area.bounds();
            // A word alone may go out of it by as much as nobody sees.
            let is_word = !line.text.trim().contains(' ');
            let give = if is_word { 0.101 } else { 1e-3 };
            let inside = from > x0 - give && to < x1 + give;
            assert!(inside, "{label}: {line:?}");
        }
    }
    assert!(made > 4 * refused, "{made} made and {refused} refused");
}

/// **However the lines of a paragraph that has words from right to left are drawn, it is
/// extracted as the text it is given**, line for line: in a run each or in one for every
/// word, from the left or from the right, in several colours, clips and sequences, whether
/// anything says which way it goes or not, and whatever words its lines begin and end in.
#[test]
fn any_change_is_extracted_as_it_reads() {
    let mut read_back = 0;
    for seed in 0..192 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let way = [RightToLeft, LeftToRight][usize::from(chance.below(4) == 0)];
        let mut is = |of: usize| chance.below(of) == 0;
        let drawing = Drawing {
            is_tagged: !is(5),
            is_apart: is(3),
            is_declared: is(2),
            in_words: !is(4),
            from_the_right: is(2),
            is_clipped: is(4),
            is_grey: is(2),
        };
        let (words, lines) = chance.words(way, false);
        let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
        let label = format!("{seed}: {drawing:?} {lines:?}");
        let document = document(&label, |page| drawing.set(page, 380.0, &lines, way));
        let was = words.join(" ");
        let text = chance.text(words, way, false);
        // Lines that read otherwise than what they were drawn as, and a text that stays what
        // it is, say nothing of the edit; nor does one that goes from left to right alone.
        let page = read(&document.editor(), 0).expect("the page reads");
        let is_read = matches!(page.paragraphs(), [own] if own.text == was) && text != was;
        if !is_read || !(is_turned(&was) || is_turned(&text)) {
            continue;
        }
        let label = format!("{label} given {text:?}");
        let Some(edited) = reworded_if_it_fits(&label, &document, &[(0, &text)]) else {
            continue;
        };
        let lines = extracted(&edited);
        let lines = lines.iter().map(|line| &**line);
        assert_eq!(joined(lines), text.replace('\u{AD}', ""), "{label}");
        read_back += 1;
    }
    assert!(read_back > 100, "{read_back} were read back");
}
