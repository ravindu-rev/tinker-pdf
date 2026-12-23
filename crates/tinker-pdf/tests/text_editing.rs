//! A page's text read and edited as paragraphs (`docs/design/text-editing.md`):
//! the lines a box of the page holds, as one text.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use tinker_pdf::page_objects::{
    apply, apply_with_faces, replace_placeholders, Edit, EditError, FaceWarning, ObjectId,
    ObjectKind, PageObject, PageObjects, Paragraph, Placeholder, Shaped,
};
use tinker_pdf::shaping::{cluster_texts, write_run, Run};
use tinker_pdf::{
    Alignment, Document, DocumentBuilder, DocumentEditor, FontMetrics, Glyph, PageBuilder, Quad,
    Tag, WritingMode,
};
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{self, BaseDirection};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::Shaper;

mod content_grammar_support;
mod render_support;
mod text_edit_support;
mod written_support;
use text_edit_support::{
    builder, content, down, draws_as, fonts, in_glyphs, open, program, read, reworded, saved,
    shown, text, tight, width, BOLD, SANS, WHOLE,
};
use written_support::authored;

/// What a line shows by one operator: the text, the name of its font and its size;
/// and the element inside the paragraph that it is shown in, where one is.
type Piece = (&'static str, &'static str, f64, Option<&'static str>);

/// The width of `text` in `font` at `size`, by the widths [`builder`] states.
fn wide(text: &str, font: &str, size: f64) -> f64 {
    let face: &[u8] = if font == "F1" { &BOLD } else { &SANS };
    text.chars().map(|c| width(face, c)).sum::<f64>() * size
}

/// Draws `lines` one under another, `leading` apart, the first on a baseline at
/// `y`, each begun at `x` and every piece of it where the one before ended.
fn draw(page: &mut PageBuilder, (x, y): (f64, f64), leading: f64, lines: &[&[Piece]]) {
    for (line, y) in lines
        .iter()
        .zip((0..).map(|line| y - f64::from(line) * leading))
    {
        let mut x = x;
        for (text, font, size, inside) in *line {
            let shown = format!("BT /{font} {size} Tf {x} {y} Td ({text}) Tj ET");
            match inside {
                Some(tag) => page.tagged(tag.as_bytes(), |page| page.raw(shown.as_bytes())),
                None => page.raw(shown.as_bytes()),
            }
            x += wide(text, font, *size);
        }
    }
}

/// The `/MCID` `content` shows `text` under: the last one it wrote before it.
#[track_caller]
fn mcid_of(content: &str, text: &str) -> u32 {
    let (before, _) = content
        .split_once(&format!("({text})"))
        .expect("it is shown");
    let (_, last) = before.rsplit_once("/MCID ").expect("it is marked");
    let digits: String = last.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().expect("a number")
}

/// What the glyphs of the run `object` of `page` at `glyphs` say one by one.
#[track_caller]
fn said(page: &PageObjects, object: &ObjectId, glyphs: std::ops::Range<usize>) -> String {
    let Some(ObjectKind::Text(run)) = page.object(object).map(|object| &object.kind) else {
        panic!("{object} is a run");
    };
    run.glyphs[glyphs]
        .iter()
        .map(|glyph| &*glyph.text)
        .collect()
}

/// The texts of `paragraphs`.
fn texts(paragraphs: &[Paragraph]) -> Vec<&str> {
    paragraphs
        .iter()
        .map(|paragraph| &*paragraph.text)
        .collect()
}

/// The texts of the lines of `paragraph`.
fn lines(paragraph: &Paragraph) -> Vec<&str> {
    paragraph.lines.iter().map(|line| &*line.text).collect()
}

/// A page the builder drew by `draw`, with the fonts of [`builder`].
#[track_caller]
fn page(label: &str, draw: impl FnOnce(&mut PageBuilder)) -> (Document, PageObjects) {
    let mut builder: DocumentBuilder = builder();
    builder.add_page(400.0, 400.0, draw);
    let document = authored(label, builder.finish());
    let page = read(&document.editor(), 0);
    (document, page)
}

/// The exit criterion of ED-02.2: paragraphs the builder tagged read back with the
/// lines it drew, the runs of each with their fonts and their sizes, and the
/// `/MCID` each of them was drawn under.
#[test]
fn a_tagged_paragraph_is_read_with_its_lines() {
    let first: &[&[Piece]] = &[
        &[
            ("The first line is set in a ", "F0", 12.0, None),
            ("bold", "F1", 12.0, None),
            (" face, ", "F0", 12.0, None),
        ],
        &[("and the second in one run", "F0", 12.0, None)],
        &[("alone.", "F0", 12.0, None)],
    ];
    let second: &[&[Piece]] = &[
        &[
            ("What a ", "F0", 10.0, None),
            ("span", "F1", 10.0, Some("Span")),
            (" shows is in its line,", "F0", 10.0, None),
        ],
        &[
            ("as a ", "F0", 10.0, None),
            ("link", "F0", 8.0, Some("Link")),
        ],
        &[("is.", "F0", 10.0, None)],
    ];
    let heading: &[&[Piece]] = &[&[("A heading", "F1", 18.0, None)]];
    let drawn = [
        ("H1", (40.0, 360.0), 20.0, heading),
        ("P", (40.0, 320.0), 14.0, first),
        ("P", (40.0, 250.0), 12.0, second),
    ];
    let (document, page) = page("a tagged page", |page| {
        for (tag, at, leading, lines) in drawn {
            page.tagged(tag.as_bytes(), |page| draw(page, at, leading, lines));
        }
        page.text(b"F0", 9.0, 40.0, 20.0, "No element has this");
    });
    let content = content(&document, 0);

    let paragraphs = page.paragraphs();
    assert_eq!(
        texts(paragraphs),
        [
            "A heading",
            "The first line is set in a bold face, and the second in one run alone.",
            "What a span shows is in its line, as a link is.",
            "No element has this",
        ]
    );
    assert_eq!(paragraphs[3].element, None);
    let mut runs = 0;
    for (paragraph, (tag, _, _, lines)) in paragraphs.iter().zip(drawn) {
        let element = paragraph.element.as_ref().expect("an element has it");
        assert_eq!((&*element.raw_type, &*element.standard_type), (tag, tag));
        assert!(element.reference.is_some(), "the builder writes it so");
        assert_eq!(paragraph.lines.len(), lines.len());
        for (line, pieces) in paragraph.lines.iter().zip(lines) {
            let drawn: String = pieces.iter().map(|(text, ..)| *text).collect();
            assert_eq!(line.text, drawn);
            assert_eq!(line.runs.len(), pieces.len(), "{drawn}");
            for (run, (text, font, size, _)) in line.runs.iter().zip(*pieces) {
                assert_eq!(run.text, *text);
                assert_eq!(run.font.name.as_deref(), Some(font.as_bytes()));
                assert_eq!(run.size, *size);
                assert_eq!(run.mcid, Some(mcid_of(&content, text)), "{text}");
                assert_eq!(run.stated, None);
                assert_eq!(said(&page, &run.object, run.glyphs.clone()), *text);
                runs += 1;
            }
        }
    }
    assert_eq!(runs, 12);
    // And no two of them have it all alike.
    let numbers: Vec<Option<u32>> = paragraphs[2].lines[0]
        .runs
        .iter()
        .map(|run| run.mcid)
        .collect();
    assert_eq!(numbers, [Some(2), Some(3), Some(4)]);
}

/// A line is what stands along one baseline, and lines go from the top down,
/// whatever order and in how many pieces they are drawn.
#[test]
fn lines_are_read_where_they_stand() {
    let (_, page) = page("lines out of order", |page| {
        page.tagged(b"P", |page| {
            page.raw(b"BT /F0 10 Tf 40 276 Td (last of them.) Tj ET");
            page.raw(b"BT /F0 10 Tf 40 300 Td (One) Tj 0 -12 Td (is under it, and the) Tj ET");
            // Beside the first, and a figure raised over it.
            page.raw(b"BT /F1 10 Tf 62 300 Td (line) Tj /F0 6 Tf 4 Ts (2) Tj ET");
        });
    });
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph");
    };
    assert_eq!(
        lines(paragraph),
        ["One line2", "is under it, and the", "last of them."]
    );
    assert_eq!(
        paragraph.text,
        "One line2 is under it, and the last of them."
    );
    let runs: Vec<&str> = paragraph.lines[0]
        .runs
        .iter()
        .map(|run| &*run.text)
        .collect();
    assert_eq!(runs, ["One", "line", "2"]);
}

/// Text that goes on at the head of the next column, or turned, is a paragraph of
/// its own, of the same element.
#[test]
fn a_box_is_a_paragraph() {
    let (_, page) = page("a paragraph in two columns", |page| {
        page.tagged(b"P", |page| {
            page.raw(
                b"BT /F0 10 Tf 40 62 Td (The foot of a column) Tj 0 -12 Td (goes on at) Tj ET",
            );
            page.raw(b"BT /F0 10 Tf 220 362 Td (the head of) Tj 0 -12 Td (the next one,) Tj ET");
            page.raw(b"BT /F0 10 Tf 0 1 -1 0 380 40 Tm (and up its side) Tj ET");
        });
    });
    let paragraphs = page.paragraphs();
    assert_eq!(
        texts(paragraphs),
        [
            "The foot of a column goes on at",
            "the head of the next one,",
            "and up its side"
        ]
    );
    assert_eq!(paragraphs[0].element, paragraphs[1].element);
    assert_eq!(paragraphs[1].element, paragraphs[2].element);
}

/// What stands in a line of an element is of its paragraph, however deep it is; what
/// stands apart from its lines, and a paragraph inside it, is one by itself.
#[test]
fn what_is_in_a_line_is_of_the_paragraph() {
    let shown = |page: &mut PageBuilder, x: f64, y: f64, text: &str| {
        page.raw(format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET").as_bytes());
    };
    let (_, page) = page("elements in elements", |page| {
        page.tagged(b"P", |page| {
            shown(page, 40.0, 360.0, "One ");
            page.tagged(b"Div", |page| {
                page.tagged(b"Link", |page| {
                    page.tagged(b"Odd", |page| shown(page, 60.0, 360.0, "in all "));
                });
            });
            page.tagged(b"Note", |page| shown(page, 40.0, 40.0, "A note."));
            shown(page, 95.0, 360.0, "of it.");
        });
        page.tagged(b"L", |page| {
            page.tagged(b"LI", |page| {
                page.tagged(b"Lbl", |page| shown(page, 40.0, 300.0, "1."));
                page.tagged(b"LBody", |page| {
                    shown(page, 60.0, 300.0, "The body");
                    page.tagged(b"P", |page| shown(page, 60.0, 280.0, "and its paragraph"));
                    page.tagged(b"NonStruct", |page| shown(page, 60.0, 288.0, "of an item"));
                });
            });
        });
        page.tagged(b"Odd", |page| {
            shown(page, 40.0, 240.0, "What nothing says of ");
            page.tagged(b"P", |page| shown(page, 40.0, 220.0, "beside this"));
            shown(page, 150.0, 240.0, "is one");
        });
    });
    let paragraphs = page.paragraphs();
    assert_eq!(
        texts(paragraphs),
        [
            "One in all of it.",
            "A note.",
            "1.",
            "The body of an item",
            "and its paragraph",
            "What nothing says of is one",
            "beside this",
        ]
    );
    let types: Vec<&str> = paragraphs
        .iter()
        .filter_map(|paragraph| Some(&*paragraph.element.as_ref()?.standard_type))
        .collect();
    assert_eq!(types, ["P", "Note", "Lbl", "LBody", "P", "Odd", "P"]);
}

/// A sequence that states a text reads as that, its glyphs one unit where they say
/// something else themselves, on one line or on several; where they say the same it
/// is only told.
#[test]
fn a_stated_text_is_read_in_place_of_the_glyphs() {
    let (_, page) = page("texts stated", |page| {
        page.tagged(b"P", |page| {
            page.raw(b"BT /F0 10 Tf 40 300 Td (A dif) Tj ET");
            assert!(page.begin_stated("fi"));
            page.raw(b"BT /F0 10 Tf 80 300 Td (xy) Tj ET");
            assert!(page.end_stated());
            assert!(page.begin_stated("same"));
            page.raw(b"BT /F0 10 Tf 95 300 Td (same) Tj ET");
            assert!(page.end_stated());
        });
        page.tagged(b"P", |page| {
            page.raw(b"BT /F0 10 Tf 40 240 Td (By ) Tj ET");
            assert!(page.begin_stated("two lines of it"));
            page.raw(b"BT /F0 10 Tf 60 240 Td (qqqq) Tj ET");
            page.raw(b"BT /F0 10 Tf 40 228 Td (zz) Tj ET");
            assert!(page.end_stated());
            page.raw(b"BT /F0 10 Tf 60 228 Td (and on) Tj ET");
        });
        // A word parted at the end of a line says what it says.
        page.tagged(b"P", |page| {
            assert!(page.begin_stated("parted"));
            page.raw(b"BT /F0 10 Tf 40 180 Td (par-) Tj 0 -12 Td (ted) Tj ET");
            assert!(page.end_stated());
        });
    });
    let [first, second, third] = page.paragraphs() else {
        panic!("three paragraphs");
    };
    assert_eq!(first.text, "A dif fi same");
    let runs = &first.lines[0].runs;
    let says: Vec<(&str, usize)> = runs
        .iter()
        .map(|run| (&*run.text, run.glyphs.len()))
        .collect();
    assert_eq!(says, [("A dif", 5), ("fi", 2), ("same", 4)]);
    assert_eq!(runs[0].stated, None);
    for (run, text) in runs[1..].iter().zip(["fi", "same"]) {
        let scope = &page.scopes()[run.stated.expect("a sequence states it")];
        let props = scope.props.as_ref().expect("its properties");
        assert_eq!(props.actual_text.as_deref(), Some(text));
    }

    assert_eq!(second.text, "By two lines of it and on");
    assert_eq!(lines(second), ["By two lines of it", " and on"]);
    assert_eq!(second.lines[1].runs[0].text, "");
    assert_eq!(second.lines[1].runs[0].glyphs, 0..2);

    assert_eq!(third.text, "par\u{AD}ted");
    assert_eq!(lines(third), ["par-", "ted"]);
}

/// What the lines are joined by is what the break between them stood for.
#[test]
fn lines_join_as_their_break_says() {
    let joined = |above: &str, below: &str| -> String {
        let (_, page) = page("two lines", |page| {
            page.tagged(b"P", |page| {
                for (text, y) in [(above, 300.0), (below, 288.0)] {
                    // A soft hyphen at the end of a line is drawn as a hyphen.
                    let drawn = text.replace('\u{AD}', "-");
                    let mut glyphs = in_glyphs(&drawn);
                    for (glyph, (at, c)) in glyphs.iter_mut().zip(text.char_indices()) {
                        glyph.text = &text[at..at + c.len_utf8()];
                    }
                    page.glyphs(b"C0", 10.0, 40.0, y, &glyphs);
                }
            });
        });
        page.paragraphs()[0].text.clone()
    };
    for (above, below, text) in [
        ("two", "words", "two words"),
        ("drawn ", "space", "drawn space"),
        ("Stop!", "Go", "Stop! Go"),
        ("hyphen-", "ation", "hyphen\u{AD}ation"),
        ("soft\u{AD}", "Hyphen", "soft\u{AD}Hyphen"),
        ("the Anglo-", "Saxon", "the Anglo-Saxon"),
        ("1990-", "1995", "1990-1995"),
        ("either/", "or", "either/or"),
        ("a dash -", "and on", "a dash - and on"),
    ] {
        assert_eq!(joined(above, below), text);
    }
}

/// Whether the corners of `area` are those of the upright box `(x0, y0, x1, y1)`.
#[track_caller]
fn assert_box(area: &Quad, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
    let upright = Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    };
    assert_quad(area, &upright);
}

#[track_caller]
fn assert_quad(area: &Quad, expected: &Quad) {
    let corners = |quad: &Quad| [quad.ul, quad.ur, quad.ll, quad.lr];
    let near = |((x, y), (other_x, other_y)): ((f64, f64), (f64, f64))| {
        (x - other_x).abs() < 1e-6 && (y - other_y).abs() < 1e-6
    };
    let all = corners(area).into_iter().zip(corners(expected)).all(near);
    assert!(all, "{area:?}\n{expected:?}");
}

/// The exit criterion of ED-02.4: of a paragraph of each alignment the box, the
/// leading, the space between words and the alignment are what it was set by.
#[test]
fn box_and_alignment_are_read() {
    let text = [
        "The first line of a paragraph set",
        "so that every one of its lines",
        "has a place of its own to begin at",
        "and to end.",
    ];
    let (left, right, top, leading, size) = (60.0, 260.0, 300.0, 13.0, 10.0);
    let widths = text.map(|text| wide(text, "F0", size));
    let widest = widths.into_iter().fold(0.0, f64::max);
    for alignment in [
        Alignment::Left,
        Alignment::Right,
        Alignment::Center,
        Alignment::Justify,
    ] {
        // Where each line begins, what is added to its spaces, and where it ends.
        let set = |line: usize| {
            let room = right - left - widths[line];
            let spaces = text[line].matches(' ').count() as f64;
            match alignment {
                Alignment::Right => (right - widths[line], 0.0, right),
                Alignment::Center => (left + room / 2.0, 0.0, right - room / 2.0),
                Alignment::Justify if line + 1 < text.len() => (left, room / spaces, right),
                _ => (left, 0.0, left + widths[line]),
            }
        };
        let y = |line: usize| top - line as f64 * leading;
        let (_, page) = page("a paragraph set", |page| {
            page.tagged(b"P", |page| {
                for (line, text) in text.iter().enumerate() {
                    let ((x, word, _), y) = (set(line), y(line));
                    let shown = format!("BT /F0 {size} Tf {word} Tw {x} {y} Td ({text}) Tj ET");
                    page.raw(shown.as_bytes());
                }
            });
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph");
        };
        let sides = match alignment {
            Alignment::Left => (left, left + widest),
            Alignment::Right => (right - widest, right),
            Alignment::Center => ((left + right - widest) / 2.0, (left + right + widest) / 2.0),
            Alignment::Justify => (left, right),
        };
        assert_eq!(paragraph.alignment, alignment);
        assert_box(
            &paragraph.area,
            (sides.0, y(3) - 0.2 * size, sides.1, y(0) + 0.8 * size),
        );
        assert!((paragraph.leading - leading).abs() < 1e-9);
        let space = paragraph.word_spacing.expect("it has words");
        assert!((space - wide(" ", "F0", size)).abs() < 1e-9, "{space}");
        assert_eq!(
            (paragraph.rtl, paragraph.wmode),
            (false, WritingMode::Horizontal)
        );
        for (at, line) in paragraph.lines.iter().enumerate() {
            let (from, _, to) = set(at);
            assert_box(
                &line.area,
                (from, y(at) - 0.2 * size, to, y(at) + 0.8 * size),
            );
        }
    }
}

/// How a paragraph is set is told by its edges, and where they do not tell by the
/// spaces in it: an indent is no edge, and a line that fills the box by itself is not
/// one that was made to.
#[test]
fn an_alignment_is_told_by_edges_and_spaces() {
    /// A line of `/F0` at 10 points: where it begins, what it says, and where it is
    /// made to end, if it is.
    type Line<'l> = (f64, &'l str, Option<f64>);
    fn set(lines: &[Line<'_>], spaced: bool) -> Paragraph {
        let (_, page) = page("a paragraph set", |page| {
            page.tagged(b"P", |page| {
                for (line, (x, text, end)) in lines.iter().enumerate() {
                    let y = 300 - 12 * line;
                    let words: Vec<&str> = text.split(' ').collect();
                    let room = end.map_or(0.0, |end| end - x - wide(text, "F0", 10.0));
                    let each = room / (words.len() - 1).max(1) as f64;
                    // As `Tw`, and by a number for the whole space.
                    if spaced && line % 2 == 0 {
                        let shown = format!("BT /F0 10 Tf {each} Tw {x} {y} Td ({text}) Tj ET");
                        page.raw(shown.as_bytes());
                    } else {
                        let gap = -100.0 * (each + wide(" ", "F0", 10.0));
                        let shown = words.join(&format!(") {gap} ("));
                        page.raw(format!("BT /F0 10 Tf {x} {y} Td [({shown})] TJ ET").as_bytes());
                    }
                }
            });
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph");
        };
        paragraph.clone()
    }
    let one = "A line of the paragraph";
    let two = "which another one goes on after";
    let three = "and ends";
    // Short of the edge by less than a word.
    let long = "which one more goes on a longer way after";
    let full = Some(260.0);
    // Nearly as long as the second, and a place that both end a little short of.
    let near = "which goes on after another line";
    let even = Some(203.5);
    let right = |text: &str| 260.0 - wide(text, "F0", 10.0);
    let centred = |text: &str| 160.0 - wide(text, "F0", 10.0) / 2.0;
    use Alignment::{Center, Justify, Left, Right};
    let cases: [(&str, &[Line<'_>], Alignment); 18] = [
        ("one line", &[(60.0, one, None)], Left),
        (
            "indented",
            &[(75.0, one, None), (60.0, two, None), (60.0, three, None)],
            Left,
        ),
        (
            "indented and filled",
            &[(75.0, one, full), (60.0, two, full), (60.0, three, None)],
            Justify,
        ),
        (
            "hanging and filled",
            &[(45.0, one, full), (60.0, two, full), (60.0, three, None)],
            Justify,
        ),
        (
            "filled to the end",
            &[(60.0, one, full), (60.0, two, full), (60.0, three, full)],
            Justify,
        ),
        (
            "a line that fills the box by itself",
            &[(60.0, two, None), (60.0, one, None)],
            Left,
        ),
        (
            "lines that do",
            &[(60.0, two, None), (60.0, two, None), (60.0, one, None)],
            Left,
        ),
        (
            "two lines, one filled",
            &[(60.0, two, full), (60.0, one, None)],
            Justify,
        ),
        (
            "two lines, one filled and indented",
            &[(75.0, two, full), (60.0, one, None)],
            Justify,
        ),
        (
            "two lines, one filled and one of a word",
            &[(60.0, two, full), (60.0, "ends", None)],
            Justify,
        ),
        (
            "filled by little",
            &[(60.0, two, even), (60.0, near, even), (60.0, three, None)],
            Justify,
        ),
        (
            "filled, and one that ended by itself",
            &[
                (60.0, two, full),
                (60.0, three, None),
                (60.0, two, full),
                (60.0, one, None),
            ],
            Justify,
        ),
        (
            "filled, and one that ended near the edge",
            &[
                (60.0, two, full),
                (60.0, long, None),
                (60.0, two, full),
                (60.0, one, None),
            ],
            Justify,
        ),
        (
            "one that fills the box among others",
            &[(60.0, two, full), (60.0, long, None), (60.0, one, None)],
            Left,
        ),
        (
            "two at the right",
            &[(right(one), one, None), (right(two), two, None)],
            Right,
        ),
        (
            "two in the middle",
            &[(centred(two), two, None), (centred(three), three, None)],
            Center,
        ),
        (
            "three in the middle, two alike",
            &[
                (centred(two), two, None),
                (centred(three), three, None),
                (centred(three), three, None),
            ],
            Center,
        ),
        (
            "at no side",
            &[(60.0, two, None), (80.0, three, None), (70.0, three, None)],
            Left,
        ),
    ];
    let natural = wide(" ", "F0", 10.0);
    for (what, lines, alignment) in cases {
        let paragraph = set(lines, true);
        assert_eq!(paragraph.alignment, alignment, "{what}");
        assert!((paragraph.leading - 12.0).abs() < 1e-9, "{what}");
        let space = paragraph.word_spacing.expect("it has words");
        assert!((space - natural).abs() < 1e-6, "{what}: {space}");
    }

    // Where nothing shows a space, and each line is filled, that is as wide as the line
    // has it that is stretched the least.
    let lines = [(60.0, one, full), (60.0, two, full), (60.0, near, full)];
    let paragraph = set(&lines, false);
    assert_eq!(paragraph.alignment, Justify);
    let added = lines.map(|(x, text, _)| {
        let room = 260.0 - x - wide(text, "F0", 10.0);
        room / text.matches(' ').count() as f64
    });
    let least = natural + added.into_iter().fold(f64::INFINITY, f64::min);
    let space = paragraph.word_spacing.expect("it has words");
    assert!((space - least).abs() < 1e-6, "{space}");
}

/// A paragraph of a script with no spaces between words is filled where two of its
/// lines or more fill the box, and one that reads from the right is measured from
/// there.
#[test]
fn an_alignment_is_of_its_script() {
    let set = |lines: &[(f64, &str)]| -> Paragraph {
        let (_, page) = page("a paragraph of a script", |page| {
            page.tagged(b"P", |page| {
                for (line, (x, text)) in lines.iter().enumerate() {
                    // The ideographs by any glyph of one width.
                    let drawn = text.replace(|c| c >= '\u{4E00}', "M");
                    let mut glyphs = in_glyphs(&drawn);
                    for (glyph, (at, c)) in glyphs.iter_mut().zip(text.char_indices()) {
                        glyph.text = &text[at..at + c.len_utf8()];
                    }
                    page.glyphs(b"C0", 10.0, *x, 300.0 - 15.0 * line as f64, &glyphs);
                }
            });
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph");
        };
        paragraph.clone()
    };
    let (full, short) = ("\u{4E00}".repeat(12), "\u{4E8C}".repeat(5));
    let filled = set(&[(60.0, &full), (60.0, &full), (60.0, &short)]);
    assert_eq!(filled.alignment, Alignment::Justify);
    assert_eq!(filled.word_spacing, None);
    let two = set(&[(60.0, &full), (60.0, &short)]);
    assert_eq!(two.alignment, Alignment::Left);

    // As drawn, from the left.
    let words = [
        "\u{5D2}\u{5D1}\u{5D0} \u{5D5}\u{5D4}\u{5D3}",
        "\u{5D8}\u{5D7}",
    ];
    let right = |text: &str| 260.0 - text.chars().map(|c| width(&SANS, c)).sum::<f64>() * 10.0;
    let ragged = set(&[(right(words[0]), words[0]), (right(words[1]), words[1])]);
    assert_eq!((ragged.rtl, ragged.alignment), (true, Alignment::Right));
    assert_eq!(set(&[(60.0, words[0])]).alignment, Alignment::Right);
    let left = set(&[(60.0, words[0]), (60.0, words[1])]);
    assert_eq!((left.rtl, left.alignment), (true, Alignment::Left));
}

/// The numbered objects of a file, from 1 on, as its bytes: the first is its catalog.
fn numbered(objects: &[String]) -> Vec<u8> {
    let mut bytes = String::from("%PDF-1.7\n");
    for (number, object) in (1..).zip(objects) {
        bytes += &format!("{number} 0 obj\n{object}\nendobj\n");
    }
    let size = objects.len() + 1;
    bytes += &format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n");
    bytes.into_bytes()
}

/// A box is where the page has it: turned as its lines are, down its columns, and
/// drawn by a form as the form is placed, upside down in the form's own space.
#[test]
fn a_box_is_where_the_page_shows_it() {
    let words = ["Up the side of", "a page"];
    let widest = wide(words[0], "F0", 10.0);
    let (_, turned) = page("a paragraph turned", |page| {
        page.tagged(b"P", |page| {
            let [one, two] = words;
            let shown =
                format!("BT /F0 10 Tf 12 TL 0 1 -1 0 100 40 Tm ({one}) Tj T* ({two}) Tj ET");
            page.raw(shown.as_bytes());
        });
    });
    let paragraph = &turned.paragraphs()[0];
    assert_quad(
        &paragraph.area,
        &Quad {
            ul: (92.0, 40.0),
            ur: (92.0, 40.0 + widest),
            ll: (114.0, 40.0),
            lr: (114.0, 40.0 + widest),
        },
    );
    assert!((paragraph.leading - 12.0).abs() < 1e-9);

    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| {
            page.glyphs(b"C0", 10.0, 300.0, 300.0, &in_glyphs("One column"));
            page.glyphs(b"C0", 10.0, 284.0, 300.0, &in_glyphs("and on"));
        });
    });
    let columns = read(&open(&down(&builder.finish())).editor(), 0);
    let paragraph = &columns.paragraphs()[0];
    // Ten em boxes down, and half of one either side of the columns.
    assert_box(&paragraph.area, (279.0, 200.0, 305.0, 300.0));
    assert_box(&paragraph.lines[1].area, (279.0, 240.0, 289.0, 300.0));
    assert!((paragraph.leading - 16.0).abs() < 1e-9);
    assert_eq!(
        (paragraph.wmode, paragraph.alignment),
        (WritingMode::Vertical, Alignment::Left)
    );

    let content = "BT /F1 10 Tf 1 0 0 -1 40 50 Tm (four) Tj 1 0 0 -1 40 62 Tm (six at) Tj ET";
    let widths = "500 ".repeat(95);
    let page = "/P <</MCID 0>> BDC /A Do EMC";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> >>"
            .to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /XObject << /A 5 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 200 200] /Matrix [2 0 0 -2 0 400] \
             /Resources << /Font << /F1 6 0 R >> >> /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 32 /LastChar 126 \
             /Widths [{widths}] >>"
        ),
        "<< /Type /StructTreeRoot /K 8 0 R >>".to_owned(),
        "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K 0 >>".to_owned(),
    ];
    let page = read(&open(&numbered(&objects)).editor(), 0);
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph");
    };
    assert_eq!(paragraph.text, "four six at");
    // Twice as large, from the top of the page down.
    assert_box(&paragraph.area, (80.0, 272.0, 140.0, 316.0));
    assert!((paragraph.leading - 24.0).abs() < 1e-9);
}

/// What a form draws is of the element that claims the sequence the form stands in,
/// or one of the form's own: by the stream the claim names, or where it names none
/// by the only one there is with a sequence of the number (14.7.4.2).
#[test]
fn what_a_form_draws_is_claimed_where_it_is_drawn() {
    let form = |content: &str| {
        let length = content.len();
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 400 400] /Length {length} \
             /Resources << /Font << /F1 7 0 R >> >> >>\nstream\n{content}\nendstream"
        )
    };
    let text = |y: u32, text: &str| format!("BT /F1 10 Tf 40 {y} Td ({text}) Tj ET");
    let page = "/P <</MCID 0>> BDC /A Do EMC /B Do /C Do";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> >>"
            .to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> \
         /XObject << /A 5 0 R /B 6 0 R /C 14 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
        form(&format!(
            "{} {}",
            text(300, "In a form"),
            text(288, "on two lines")
        )),
        form(&format!(
            "/P <</MCID 0>> BDC {} EMC",
            text(260, "By a stream")
        )),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        "<< /Type /StructTreeRoot /K 9 0 R >>".to_owned(),
        "<< /Type /StructElem /S /Document /P 8 0 R /K [10 0 R 11 0 R 12 0 R 13 0 R] >>".to_owned(),
        "<< /Type /StructElem /S /H1 /P 9 0 R /Pg 3 0 R \
         /K << /Type /MCR /Stm 6 0 R /MCID 0 >> >>"
            .to_owned(),
        "<< /Type /StructElem /S /P /P 9 0 R /Pg 3 0 R /K 0 >>".to_owned(),
        "<< /Type /StructElem /S /H2 /P 9 0 R /Pg 3 0 R /K 5 >>".to_owned(),
        // One no stream has, and one that is an annotation's.
        "<< /Type /StructElem /S /H3 /P 9 0 R /Pg 3 0 R \
         /K [9 << /Type /MCR /Stm 6 0 R /StmOwn 7 0 R /MCID 0 >>] >>"
            .to_owned(),
        form(&format!(
            "/P <</MCID 5>> BDC {} EMC",
            text(240, "By its number")
        )),
    ];
    let page = read(&open(&numbered(&objects)).editor(), 0);
    let paragraphs = page.paragraphs();
    assert_eq!(
        texts(paragraphs),
        ["By a stream", "In a form on two lines", "By its number"]
    );
    let of = |paragraph: &Paragraph| {
        let element = paragraph.element.as_ref().expect("an element has it");
        let runs = paragraph.lines.iter().flat_map(|line| &line.runs);
        let runs = runs.map(|run| (run.object.to_string(), run.mcid));
        (element.standard_type.clone(), runs.collect::<Vec<_>>())
    };
    let by = |object: &str, mcid| (object.to_owned(), Some(mcid));
    assert_eq!(of(&paragraphs[0]), ("H1".into(), vec![by("1/0", 0)]));
    let form = vec![by("0/0", 0), by("0/1", 0)];
    assert_eq!(of(&paragraphs[1]), ("P".into(), form));
    assert_eq!(of(&paragraphs[2]), ("H2".into(), vec![by("2/0", 5)]));
}

/// A line of Hebrew reads from the right, a number in it from the left, by one run
/// or by several; and text down columns reads from the right one to the left.
#[test]
fn a_line_reads_the_way_its_script_does() {
    let shalom = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";
    let drawn = |text: &str| text.chars().rev().collect::<String>();
    let (_, page) = page("a line of Hebrew", |page| {
        page.tagged(b"P", |page| {
            // From the left as it is drawn: the last word, the number, the first.
            page.glyphs(
                b"C0",
                10.0,
                40.0,
                300.0,
                &in_glyphs(&drawn("\u{5D0}\u{5D1}")),
            );
            page.glyphs(b"C0", 10.0, 60.0, 300.0, &in_glyphs("25"));
            page.glyphs(b"C0", 10.0, 80.0, 300.0, &in_glyphs(&drawn(shalom)));
        });
    });
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph");
    };
    assert_eq!(paragraph.text, format!("{shalom} 25 \u{5D0}\u{5D1}"));
    let runs = paragraph.lines[0].runs.iter();
    let runs: Vec<(&str, _)> = runs.map(|run| (&*run.text, run.glyphs.clone())).collect();
    assert_eq!(
        runs,
        [(shalom, 0..4), ("25", 0..2), ("\u{5D0}\u{5D1}", 0..2)]
    );

    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| {
            page.glyphs(b"C0", 10.0, 288.0, 300.0, &in_glyphs("the second,"));
            page.glyphs(b"C0", 10.0, 300.0, 300.0, &in_glyphs("One column and"));
        });
    });
    let page = read(&open(&down(&builder.finish())).editor(), 0);
    assert_eq!(texts(page.paragraphs()), ["One column and the second,"]);
}

/// An element that states what a reader takes for its text, and one whose text is on
/// another page, change nothing of what a page shows of a paragraph.
#[test]
fn a_paragraph_is_read_page_by_page() {
    let mut builder = builder();
    for (page, text) in ["begins here", "and ends here"].into_iter().enumerate() {
        builder.add_page(200.0, 200.0, |on| {
            let tag = Tag::new(b"P")
                .keyed(7, page as u64)
                .actual_text("spoken so");
            on.tagged_with(&tag, |on| on.text(b"F0", 10.0, 20.0, 100.0, text));
        });
    }
    let editor = open(&builder.finish()).editor();
    let reader = tinker_pdf::page_objects::Reader::new(&editor).expect("a view");
    let read = [0, 1].map(|index| reader.page(index).expect("the page"));
    assert_eq!(texts(read[0].paragraphs()), ["begins here"]);
    assert_eq!(texts(read[1].paragraphs()), ["and ends here"]);
    assert_eq!(
        read[0].paragraphs()[0].element,
        read[1].paragraphs()[0].element
    );
}

/// `text` broken as a producer breaks it into lines of `/F0` at 10 points, of which
/// that at `n` is no wider than `measure(n)`.
fn broken(text: &str, measure: impl Fn(usize) -> f64) -> Vec<String> {
    broken_by(text, |text| wide(text, "F0", 10.0), measure)
}

/// The same, each as wide as `wide` has it.
fn broken_by(
    text: &str,
    wide: impl Fn(&str) -> f64,
    measure: impl Fn(usize) -> f64,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let at = lines.len().saturating_sub(1);
        match lines.last_mut() {
            Some(line) if wide(&format!("{line} {word}")) <= measure(at) => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// Draws `text` in `/F0` at 10 points, 12 from line to line, in a column from `x` on
/// that is `measure` wide, the first line `indent` in; and says where the next is.
fn flow(page: &mut PageBuilder, text: &str, (x, y): (f64, f64), measure: f64, indent: f64) -> f64 {
    let begins = |line: usize| if line == 0 { indent } else { 0.0 };
    let mut y = y;
    for (at, line) in broken(text, |line| measure - begins(line))
        .iter()
        .enumerate()
    {
        let x = x + begins(at);
        page.raw(format!("BT /F0 10 Tf {x} {y} Td ({line}) Tj ET").as_bytes());
        y -= 12.0;
    }
    y
}

/// Four paragraphs of several lines each.
const PROSE: [&str; 4] = [
    "The first paragraph of the page goes on over several lines, each of which ends where \
     the next word would not fit, as the lines of any text do, and its last one ends where \
     its text does.",
    "The second one stands under it, and is not a part of it, however near the two are, for \
     whoever set them left something between them that says so.",
    "The third is a short one.",
    "The fourth again has lines enough to be told for what it is, and a last one after which \
     nothing comes.",
];

/// The exit criterion of ED-02.3: on pages no element claims anything of, several
/// paragraphs one under another and two columns of them come to the paragraphs the
/// builder drew, and none of them spans a column.
#[test]
fn an_untagged_paragraph_is_grouped() {
    // Told apart by an indent, by the space between them, and by neither, where only
    // a line that ends short says it.
    let any = [150.0, 220.0, 320.0];
    let ends_short = [150.0, 200.0, 320.0];
    for (indent, apart, measures) in [(15.0, 0.0, any), (0.0, 6.0, any), (0.0, 0.0, ends_short)] {
        for measure in measures {
            let (_, page) = page("paragraphs one under another", |page| {
                page.raw(b"BT /F1 16 Tf 40 385 Td (A heading over them) Tj ET");
                let mut y = 360.0;
                for text in PROSE {
                    y = flow(page, text, (40.0, y), measure, indent) - apart;
                }
            });
            let mut drawn = vec!["A heading over them"];
            drawn.extend(PROSE);
            let paragraphs = page.paragraphs();
            assert_eq!(texts(paragraphs), drawn, "{indent} {apart} {measure}");
            assert!(paragraphs.iter().all(|one| one.element.is_none()));
        }
    }

    // Two columns, each drawn whole or a line of the two at a time.
    let columns = [[PROSE[0], PROSE[2]], [PROSE[1], PROSE[3]]];
    for by_rows in [false, true] {
        let (_, page) = page("two columns", |page| {
            let mut shown = Vec::new();
            for (texts, x) in columns.iter().zip([40.0, 210.0]) {
                let mut y = 360.0;
                for text in texts {
                    for (at, line) in broken(text, |_| 150.0).into_iter().enumerate() {
                        let indent = if at == 0 { 10.0 } else { 0.0 };
                        shown.push((x + indent, y, line));
                        y -= 12.0;
                    }
                }
            }
            if by_rows {
                shown.sort_by(|a, b| f64::total_cmp(&b.1, &a.1));
            }
            for (x, y, line) in shown {
                page.raw(format!("BT /F0 10 Tf {x} {y} Td ({line}) Tj ET").as_bytes());
            }
        });
        let paragraphs = page.paragraphs();
        assert_eq!(texts(paragraphs), columns.concat());
        for (paragraph, x) in paragraphs.iter().zip([40.0, 40.0, 210.0, 210.0]) {
            let (from, _, to, _) = paragraph.area.bounds();
            assert!(from >= x - 1e-9 && to <= x + 160.0, "{from} {to}");
        }
    }
}

/// A column goes down between two parts of a line where the lines beside it leave it
/// room to: the labels of a list and the cells of a table are paragraphs of their
/// own, and a line set wide between two others is one line.
#[test]
fn a_line_is_cut_where_a_column_goes_down() {
    let items = [PROSE[2], PROSE[1], "An item of one line.", PROSE[3]];
    let (_, list) = page("a list", |page| {
        let mut y = 360.0;
        for (at, text) in items.iter().enumerate() {
            page.raw(format!("BT /F0 10 Tf 40 {y} Td ({}.) Tj ET", at + 1).as_bytes());
            y = flow(page, text, (60.0, y), 200.0, 0.0);
        }
    });
    let labels = ["1.", "2.", "3.", "4."];
    let drawn: Vec<&str> = labels
        .into_iter()
        .zip(items)
        .flat_map(|(a, b)| [a, b])
        .collect();
    assert_eq!(texts(list.paragraphs()), drawn);

    let (_, table) = page("cells", |page| {
        for (row, cells) in [["Apples", "12"], ["Pears and", "7"], ["Quinces", "30"]]
            .iter()
            .enumerate()
        {
            for (cell, x) in cells.iter().zip([40, 110]) {
                let y = 330 - 20 * row;
                page.raw(format!("BT /F0 10 Tf {x} {y} Td ({cell}) Tj ET").as_bytes());
            }
        }
    });
    assert_eq!(
        texts(table.paragraphs()),
        ["Apples", "12", "Pears and", "7", "Quinces", "30"]
    );

    // A justified paragraph of few words a line, each in a text object of its own.
    let (_, narrow) = page("few words", |page| {
        let lines: [&[(&str, f64)]; 4] = [
            &[("Considerable", 40.0), ("room", 117.0)],
            &[("stands", 40.0), ("here", 86.0), ("then", 120.0)],
            &[("between", 40.0), ("another", 104.0)],
            &[("two.", 40.0)],
        ];
        for (line, words) in lines.iter().enumerate() {
            for (word, x) in *words {
                let y = 330 - 12 * line;
                page.raw(format!("BT /F0 10 Tf {x} {y} Td ({word}) Tj ET").as_bytes());
            }
        }
    });
    assert_eq!(
        texts(narrow.paragraphs()),
        ["Considerable room stands here then between another two."]
    );
}

/// A list whose labels stand in its lines is divided into its items, whether what goes
/// on under one stands in from the label or not, and whether a line has room left or
/// not; and a paragraph whose first line alone stands out is one.
#[test]
fn a_list_is_divided_into_its_items() {
    let read = |hangs: f64, texts: &[&str]| {
        let (_, page) = page("items", |page| {
            let mut y = 360.0;
            for text in texts {
                let begins = |line: usize| if line == 0 { 0.0 } else { hangs };
                for (at, line) in broken(text, |line| 180.0 - begins(line)).iter().enumerate() {
                    let x = 40.0 + begins(at);
                    page.raw(format!("BT /F0 10 Tf {x} {y} Td ({line}) Tj ET").as_bytes());
                    y -= 12.0;
                }
            }
        });
        let texts = page
            .paragraphs()
            .iter()
            .map(|paragraph| paragraph.text.clone());
        texts.collect::<Vec<String>>()
    };
    let dashes = [
        "- The first of the items goes on over its line, and over another one that is as long.",
        "- The next one has a second line, and fills the measure of the two of them",
        "- So nothing but the dash says that this is another of them.",
    ];
    let numbers = [
        "1. The first of the items goes on over its line, and over another one that is as long.",
        "2) The next is one line, and it is full",
        "\\(iii\\) So nothing but its number says that this is another of them.",
    ];
    for hangs in [0.0, 7.0, 20.0] {
        assert_eq!(read(hangs, &dashes), dashes, "{hangs}");
        let numbers = numbers.map(|text| text.replace('\\', ""));
        let drawn = numbers
            .each_ref()
            .map(|text| text.replace('(', "\\(").replace(')', "\\)"));
        assert_eq!(
            read(hangs, &drawn.each_ref().map(|text| &**text)),
            numbers,
            "{hangs}"
        );
    }
    // With no label the entries of a glossary are told by how their first lines stand.
    let entries = [PROSE[0], PROSE[1], PROSE[3]];
    assert_eq!(read(20.0, &entries), entries);
}

/// One line over an indented one is a paragraph where a line after that goes back out
/// again, and is the first of a paragraph where none does.
#[test]
fn an_indent_is_told_by_the_line_after_it() {
    let read = |drawn: &[(f64, &str)]| {
        let (_, page) = page("indents", |page| {
            for (line, (x, text)) in drawn.iter().enumerate() {
                let y = 330 - 12 * line;
                page.raw(format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET").as_bytes());
            }
        });
        let texts = page
            .paragraphs()
            .iter()
            .map(|paragraph| paragraph.text.clone());
        texts.collect::<Vec<String>>()
    };
    let one = "One line that fills the whole measure";
    let two = "and an indented one that does so too";
    assert_eq!(
        read(&[(40.0, one), (52.0, two), (40.0, "and goes on under it.")]),
        [
            one,
            "and an indented one that does so too and goes on under it."
        ]
    );
    assert_eq!(
        read(&[(40.0, one), (52.0, two), (52.0, "and goes on under it.")]),
        [[one, two, "and goes on under it."].join(" ")]
    );
    assert_eq!(read(&[(40.0, one), (52.0, two)]), [[one, two].join(" ")]);
}

/// A page may have text both ways: what a paragraph of the tree has is told first, and
/// the rest as its lines show it, what an element that only groups others has by itself.
#[test]
fn a_tagged_page_has_the_rest_of_its_text() {
    let section = "What a section holds without a paragraph is told by its lines.";
    let (_, page) = page("tagged in part", |page| {
        flow(page, "A running head", (40.0, 385.0), 200.0, 0.0);
        page.tagged(b"Sect", |page| {
            flow(page, section, (40.0, 340.0), 150.0, 0.0);
            page.tagged(b"P", |page| {
                flow(page, PROSE[2], (40.0, 300.0), 100.0, 0.0);
            });
        });
        page.raw(b"/Artifact BMC");
        flow(page, "Page 1", (40.0, 40.0), 200.0, 0.0);
        page.raw(b"EMC");
    });
    let of = |paragraph: &Paragraph| {
        let element = paragraph.element.as_ref();
        let element = element.map(|element| element.standard_type.clone());
        (paragraph.text.clone(), element)
    };
    let read: Vec<(String, Option<String>)> = page.paragraphs().iter().map(of).collect();
    let told = |text: &str, element: Option<&str>| (text.to_owned(), element.map(str::to_owned));
    assert_eq!(read[0], told(PROSE[2], Some("P")));
    let mut rest = read[1..].to_vec();
    rest.sort_unstable();
    assert_eq!(
        rest,
        [
            told("A running head", None),
            told("Page 1", None),
            told(section, Some("Sect")),
        ]
    );
}

/// A space is as wide as its font has it: neither the lines of a typewriter's text nor
/// those with ideographic spaces are cut at one, even where one stands under another.
#[test]
fn a_wide_space_of_a_font_cuts_no_line() {
    let mut builder = builder();
    assert!(builder.add_base_font(b"F2", b"Courier"));
    let lines = [
        "One word stands over the other in",
        "all the lines of this text, as it",
        "may.  Two spaces end a sentence.",
        "Yes.  And one after another does.",
    ];
    builder.add_page(400.0, 400.0, |page| {
        for (line, text) in lines.iter().enumerate() {
            let y = 330 - 12 * line;
            page.raw(format!("BT /F2 10 Tf 40 {y} Td ({text}) Tj ET").as_bytes());
        }
    });
    let document = authored("a typewriter's text", builder.finish());
    let page = read(&document.editor(), 0);
    assert_eq!(texts(page.paragraphs()), [lines.join(" ")]);
}

/// The lines of a paragraph in the middle of the page are one, as those at its other
/// side are, and as lines turned and columns are.
#[test]
fn an_untagged_paragraph_is_of_any_setting() {
    let text = PROSE[1];
    let at = |place: &dyn Fn(f64) -> f64| {
        page("lines at a place", |page| {
            for (line, text) in broken(text, |_| 160.0).iter().enumerate() {
                let (x, y) = (place(wide(text, "F0", 10.0)), 330 - 12 * line);
                page.raw(format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET").as_bytes());
            }
        })
        .1
    };
    let centred = at(&|wide| 200.0 - wide / 2.0);
    assert_eq!(texts(centred.paragraphs()), [text]);
    let right = at(&|wide| 300.0 - wide);
    assert_eq!(texts(right.paragraphs()), [text]);
    assert_eq!(right.paragraphs()[0].alignment, Alignment::Right);

    let lines = broken(text, |_| 160.0).join(") Tj T* (");
    let turned = page("lines turned", |page| {
        page.raw(format!("BT /F0 10 Tf 12 TL 0 1 -1 0 60 40 Tm ({lines}) Tj ET").as_bytes());
    });
    assert_eq!(texts(turned.1.paragraphs()), [text]);

    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        // Every letter of a column is an em of it.
        let down = |text: &str| 10.0 * text.chars().count() as f64;
        for (column, line) in broken_by(text, down, |_| 220.0).iter().enumerate() {
            let x = 300.0 - 12.0 * column as f64;
            page.glyphs(b"C0", 10.0, x, 300.0, &in_glyphs(line));
        }
    });
    let page = read(&open(&down(&builder.finish())).editor(), 0);
    assert_eq!(texts(page.paragraphs()), [text]);
    assert_eq!(page.paragraphs()[0].wmode, WritingMode::Vertical);
}

/// Paragraphs of a script with no spaces between words, whose lines may end beside any
/// letter of it, are told by their indents and by a line that ends short of them; and
/// those of one that reads from the right by what its lines leave free at the left.
#[test]
fn an_untagged_paragraph_is_of_its_script() {
    let draw = |lines: &[(f64, &str)]| {
        let (_, page) = page("lines of a script", |page| {
            for (line, (x, text)) in lines.iter().enumerate() {
                // The ideographs by letters of one width.
                let drawn = ["\u{4E00}H", "\u{4E8C}N", "\u{4E09}U", "\u{3002}D"]
                    .iter()
                    .fold((*text).to_owned(), |drawn, as_drawn| {
                        let (from, to) = as_drawn.split_at(3);
                        drawn.replace(from, to)
                    });
                let mut glyphs = in_glyphs(&drawn);
                for (glyph, (at, c)) in glyphs.iter_mut().zip(text.char_indices()) {
                    glyph.text = &text[at..at + c.len_utf8()];
                }
                page.glyphs(b"C0", 10.0, *x, 300.0 - 15.0 * line as f64, &glyphs);
            }
        });
        let texts = page
            .paragraphs()
            .iter()
            .map(|paragraph| paragraph.text.clone());
        texts.collect::<Vec<String>>()
    };
    let em = 10.0 * width(&SANS, 'H');
    let [one, two] = ["\u{4E00}", "\u{4E8C}"].map(|c| c.repeat(12));
    // Its last line full too: an indent says where the next one begins.
    let indented = [
        (60.0 + 2.0 * em, &one[..30]),
        (60.0, &one[..]),
        (60.0 + 2.0 * em, &two[..30]),
        (60.0, &two[..]),
    ];
    let whole = |text: &str| [&text[..30], text].concat();
    assert_eq!(draw(&indented), [whole(&one), whole(&two)]);
    // One letter short, before what no line begins with, a line is full.
    let stop = "\u{4E09}\u{3002}\u{4E09}";
    let flush = [
        (60.0, &one[..]),
        (60.0, &one[..33]),
        (60.0, stop),
        (60.0, &two[..]),
        (60.0, &two[..9]),
    ];
    assert_eq!(
        draw(&flush),
        [
            [&one[..], &one[..33], stop].concat(),
            [&two[..], &two[..9]].concat()
        ]
    );

    // As drawn, from the left: what reads first is at the right.
    let words = |letter: char, words: &[usize]| {
        let words = words
            .iter()
            .map(|length| letter.to_string().repeat(*length));
        words.collect::<Vec<String>>().join(" ")
    };
    let right = |text: &str| 260.0 - text.chars().map(|c| width(&SANS, c)).sum::<f64>() * 10.0;
    let lines = [
        words('\u{5D0}', &[4, 6, 5, 6]),
        words('\u{5D0}', &[3, 4]),
        words('\u{5D1}', &[6, 5, 4, 6]),
        words('\u{5D1}', &[4]),
    ];
    let placed: Vec<(f64, &str)> = lines.iter().map(|line| (right(line), &**line)).collect();
    let read = |line: &str| line.split(' ').rev().collect::<Vec<&str>>().join(" ");
    assert_eq!(
        draw(&placed),
        [0, 2].map(|at| [read(&lines[at]), read(&lines[at + 1])].join(" "))
    );
}

/// What a form draws is in paragraphs of its own, once for each time it is drawn, and
/// each of them has the runs of that drawing.
#[test]
fn a_form_has_paragraphs_of_its_own() {
    let lines = broken(PROSE[3], |_| 150.0).join(") Tj T* (");
    let content = format!("BT /F1 10 Tf 12 TL 0 88 Td ({lines}) Tj ET");
    let page = "BT /F1 10 Tf 40 380 Td (A line of the page) Tj ET \
                q 1 0 0 1 40 200 cm /A Do Q q 0.5 0 0 0.5 220 200 cm /A Do Q";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 6 0 R >> \
         /XObject << /A 5 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 200 100] /Length {} \
             /Resources << /Font << /F1 6 0 R >> >> >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let page = read(&open(&numbered(&objects)).editor(), 0);
    let paragraphs = page.paragraphs();
    assert_eq!(
        texts(paragraphs),
        ["A line of the page", PROSE[3], PROSE[3]]
    );
    for (paragraph, (form, size)) in paragraphs[1..].iter().zip([("1/", 10.0), ("2/", 5.0)]) {
        let mut runs = paragraph.lines.iter().flat_map(|line| &line.runs);
        assert!(runs.all(|run| run.object.to_string().starts_with(form)));
        assert!((paragraph.leading - 1.2 * size).abs() < 1e-9);
    }
}

/// What a layer that is off hides is read, as extraction reads it, and is a paragraph
/// apart from the text that is seen, untagged or of one element.
#[test]
fn what_a_layer_hides_is_a_paragraph_of_its_own() {
    let untagged = "BT /F1 10 Tf 40 300 Td (On the page) Tj ET \
                    /OC /L BDC BT /F1 10 Tf 40 288 Td (on another day) Tj ET EMC";
    let tagged = format!("/P <</MCID 0>> BDC {untagged} EMC");
    let objects = |page: &str, off: &str| {
        [
            format!(
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R \
                 /OCProperties << /OCGs [6 0 R] /D << /OFF [{off}] >> >> >>"
            ),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << \
             /Font << /F1 5 0 R >> /Properties << /L 6 0 R >> >> >>"
                .to_owned(),
            format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /OCG /Name (A layer) >>".to_owned(),
            "<< /Type /StructTreeRoot /K 8 0 R >>".to_owned(),
            "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K 0 >>".to_owned(),
        ]
    };
    for (page, held) in [(untagged, false), (&tagged, true)] {
        for (off, says) in [
            ("", &["On the page on another day"][..]),
            ("6 0 R", &["On the page", "on another day"]),
        ] {
            let page = read(&open(&numbered(&objects(page, off))).editor(), 0);
            assert_eq!(texts(page.paragraphs()), says);
            let mut elements = page.paragraphs().iter().map(|one| one.element.is_some());
            assert!(elements.all(|one| one == held));
        }
    }
}

/// **A glyph that says nothing is a space only where it draws nothing**: a part of a
/// syllable that another glyph says is of the word it stands in, and a space the font
/// states no text for stands between two.
#[test]
fn what_says_nothing_is_a_space_where_nothing_is_drawn() {
    for (between, reads) in [("x", "andon"), (" ", "and on")] {
        let mut shown = in_glyphs("and");
        for glyph in &in_glyphs(between) {
            shown.push(tinker_pdf::Glyph {
                id: glyph.id,
                text: "",
            });
        }
        shown.extend(in_glyphs("on"));
        let (_, page) = page(reads, |page| {
            assert!(page.glyphs(b"C0", 16.0, 40.0, 300.0, &shown));
        });
        assert_eq!(texts(page.paragraphs()), [reads]);
    }
}

/// **Every glyph of an untagged page is in the paragraph it is drawn in**, whatever is
/// stated in its place and whether it says anything itself: a text of more letters
/// than its glyphs, or of fewer, one of several lines, and glyphs of no text in a line,
/// at the beginning of one and at the end, stated or not.
#[test]
fn an_untagged_paragraph_has_every_glyph_drawn_in_it() {
    let says = |text: &str, show: &str| format!("/Span <</ActualText ({text})>> BDC {show} EMC");
    let silent = "/F2 10 Tf (abc) Tj /F1 10 Tf";
    let content = |lines: &[String]| {
        let lines = lines.join(" T* ");
        format!("BT /F1 10 Tf 12 TL 40 300 Td {lines} ET")
    };
    let page = |content: &str| {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << \
             /Font << /F1 5 0 R /F2 6 0 R >> >> >>"
                .to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Pictures /FirstChar 97 /LastChar 99 \
             /Widths [500 500 500] /Encoding << /Type /Encoding \
             /Differences [97 /picture.one /picture.two /picture.three] >> >>"
                .to_owned(),
        ];
        read(&open(&numbered(&objects)).editor(), 0)
    };
    for (lines, reads) in [
        (
            vec![
                format!("{} ( art of setting) Tj", says("fine", "(xyz) Tj")),
                "(type by hand) Tj".to_owned(),
            ],
            "fine art of setting type by hand",
        ),
        (
            vec![
                format!("{} ( art of setting) Tj", says("a", "(xyz) Tj")),
                "(type by hand) Tj".to_owned(),
            ],
            "a art of setting type by hand",
        ),
        (
            vec![
                format!(
                    "(By ) Tj {}",
                    says("two whole lines", "(qqqqqq) Tj T* (zzzzzzzzz) Tj")
                ),
                "(and on) Tj".to_owned(),
            ],
            "By two whole lines and on",
        ),
        (
            vec![
                format!("(Press ) Tj {} ( to go on) Tj", says("Enter", silent)),
                "(or stop) Tj".to_owned(),
            ],
            "Press Enter to go on or stop",
        ),
        (
            vec![
                format!("{silent} ( leads the line and) Tj"),
                format!("(then ends it ) Tj {silent}"),
            ],
            " leads the line and then ends it ",
        ),
    ] {
        let content = content(&lines);
        let page = page(&content);
        assert_eq!(texts(page.paragraphs()), [reads], "{content}");
        let runs = page.paragraphs()[0]
            .lines
            .iter()
            .flat_map(|line| &line.runs);
        let shown: usize = runs.map(|run| run.glyphs.len()).sum();
        let of = |object: &PageObject| match &object.kind {
            ObjectKind::Text(run) => run.glyphs.len(),
            _ => 0,
        };
        assert_eq!(
            shown,
            page.objects().iter().map(of).sum::<usize>(),
            "{content}"
        );
    }
}

/// Noto Sans Arabic and Noto Sans Devanagari, unpacked.
static ARABIC: LazyLock<Vec<u8>> = LazyLock::new(|| {
    unpacked(include_bytes!(
        "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSansArabic-Regular.woff2"
    ))
});
static DEVANAGARI: LazyLock<Vec<u8>> = LazyLock::new(|| {
    unpacked(include_bytes!(
        "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSansDevanagari-Regular.woff2"
    ))
});

fn unpacked(face: &[u8]) -> Vec<u8> {
    tinker_pdf_font::woff::decode(face, 1 << 22).expect("the face unpacks")
}

fn metrics(face: &[u8]) -> FontMetrics {
    FontMetrics::from_bytes(face.to_vec()).expect("the face reads")
}

/// The glyphs `face` has for `text`, which goes one way, in the order they read: each
/// by its number, with what it stands for.
fn glyphs(face: &[u8], text: &str) -> Vec<(u16, String)> {
    let sfnt = Sfnt::parse(face).expect("the face reads");
    let shaper = Shaper::new(&sfnt);
    let runs = itemize(text, &bidi::Paragraph::new(text, BaseDirection::Auto));
    let glyphs = runs.iter().flat_map(|run| {
        let shaped = shaper.shape(text, run);
        let texts = cluster_texts(text, &shaped).into_iter().map(str::to_owned);
        let ids = shaped.glyphs().iter().map(|glyph| glyph.glyph);
        ids.zip(texts).collect::<Vec<_>>()
    });
    glyphs.collect()
}

/// `face` cut to `glyphs`.
fn cut(face: &[u8], glyphs: &BTreeSet<u16>) -> Vec<u8> {
    tinker_pdf_font::subset(face, glyphs).expect("the face is cut")
}

/// A page that shows `text` as `face` has it, in a composite font that embeds
/// `program`: the face, or what it was cut to.
#[track_caller]
fn set(label: &str, program: &[u8], face: &[u8], text: &str) -> PageObjects {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_cid_font(b"C0", b"Face", program));
    let sfnt = Sfnt::parse(face).expect("the face reads");
    let run = Run {
        font: b"C0",
        shaper: Shaper::new(&sfnt),
        size: 20.0,
        matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 40.0],
        text,
        direction: BaseDirection::Auto,
        colour: None,
    };
    let mut content = Vec::new();
    assert!(write_run(&mut builder, &mut content, &run));
    builder.add_page(400.0, 100.0, |page| page.raw(&content));
    let page = read(&authored(label, builder.finish()).editor(), 0);
    assert_eq!(texts(page.paragraphs()), [text], "{label}");
    page
}

/// The glyphs of `shaped`, in the order they read: each by its number, with what it
/// stands for.
fn numbers(shaped: &Shaped) -> Vec<(u16, String)> {
    let glyphs = shaped.glyphs.iter();
    let glyphs = glyphs.map(|glyph| (glyph.glyph.expect("its number"), glyph.text.clone()));
    glyphs.collect()
}

/// The exit criterion of ED-02.5: **other text for a paragraph is shaped into the
/// glyphs its font holds**, Latin, Arabic and Devanagari, letters that join and
/// conjuncts among them, and exactly the characters it holds none for are told. What
/// says which glyphs those are is the face the font's program was cut from, or the
/// program itself, where it is a whole one.
#[test]
fn new_text_is_shaped_with_the_subset() {
    /// The text as it was. Then others, each with the characters it has that no glyph is
    /// held for, and those nothing says a glyph of where no face is handed over.
    type Case = (
        &'static str,
        &'static [u8],
        &'static str,
        [(&'static str, &'static str, &'static str); 2],
    );
    let cases: [Case; 3] = [
        (
            "Latin",
            WHOLE,
            "The fine art of the day",
            [
                ("The fine craft of the day", "", ""),
                ("The fine jazz of the day", "jz", "jz"),
            ],
        ),
        // An ain, a lam, a yeh and a meem, each in the shape it has in the word before;
        // and a seen at the beginning, which stands inside a word there.
        (
            "Arabic",
            &ARABIC,
            "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645} \u{639}\u{644}\u{64A}\u{643}\u{645}",
            [
                (
                    "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645} \u{639}\u{644}\u{64A}\u{645}",
                    "",
                    "\u{639}\u{644}\u{64A}\u{645}",
                ),
                (
                    "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645} \u{633}\u{644}\u{64A}\u{645}",
                    "\u{633}",
                    "\u{633}\u{644}\u{64A}\u{645}",
                ),
            ],
        ),
        // A conjunct, and vowel signs before the consonant they follow; and an na by
        // itself, where the font has the half of it.
        (
            "Devanagari",
            &DEVANAGARI,
            "\u{939}\u{93F}\u{928}\u{94D}\u{926}\u{940} \u{92D}\u{93E}\u{937}\u{93E}",
            [
                (
                    "\u{939}\u{93F}\u{928}\u{94D}\u{926}\u{940} \u{915}\u{94D}\u{937}\u{93F}\u{924}\u{93F}",
                    "",
                    "\u{915}\u{94D}\u{93F}",
                ),
                (
                    "\u{939}\u{93F}\u{928}\u{94D}\u{926}\u{940} \u{917}\u{93E}\u{928}\u{93E}",
                    "\u{917}\u{928}",
                    "\u{917}\u{928}",
                ),
            ],
        ),
    ];
    for (script, face, old, new) in cases {
        let held = [old, new[0].0].map(|text| glyphs(face, text));
        let held: BTreeSet<u16> = held.iter().flatten().map(|(id, _)| *id).collect();
        let page = set(script, &cut(face, &held), face, old);
        let whole = set(script, face, face, old);
        for (text, lacks, untold) in new {
            let all = glyphs(face, text);
            let has = |id: u16| held.contains(&id);
            let expected: Vec<_> = all.iter().filter(|(id, _)| has(*id)).cloned().collect();
            assert_eq!(expected.len() < all.len(), !lacks.is_empty(), "{text}");
            let shaped = page
                .shaped(0, text, &[metrics(face)])
                .expect("the paragraph");
            assert_eq!(numbers(&shaped), expected, "{text}");
            assert_eq!(shaped.missing.iter().collect::<String>(), lacks, "{text}");

            // Each by the code that selects it, and of a run of the paragraph.
            let runs = &page.paragraphs()[0].lines[0].runs;
            for glyph in &shaped.glyphs {
                assert_eq!(glyph.code, glyph.glyph.map(u32::from), "{text}");
                assert!(runs.iter().any(|run| run.object == glyph.object), "{text}");
            }

            // By a whole face the font embeds nothing has to be handed over.
            let shaped = whole.shaped(0, text, &[]).expect("the paragraph");
            assert_eq!(numbers(&shaped), all, "{text}");
            assert!(shaped.missing.is_empty(), "{text}");

            // And what was cut by itself says no more than which glyph a letter has.
            let shaped = page.shaped(0, text, &[]).expect("the paragraph");
            assert_eq!(shaped.missing.iter().collect::<String>(), untold, "{text}");
            let words = text.split(' ').map(|word| -> String {
                let kept = old.split(' ').any(|was| was == word);
                let shown = |c: &char| kept || !untold.contains(*c);
                word.chars().filter(shown).collect()
            });
            let says: String = shaped.glyphs.iter().map(|glyph| &*glyph.text).collect();
            assert_eq!(says, words.collect::<Vec<_>>().join(" "));
        }
    }
}

/// The exit criterion of ED-02.6: **text that needs glyphs its font's subset has not
/// takes those from the face it was cut from, and no others**. Three of them, of letters
/// the font has a code for and of ones it has none for, in a font of one byte a code and
/// in one with a code for every glyph: the page reads as the new text, in the fonts it
/// had, and is drawn as the builder draws it with those.
#[test]
fn the_subset_gains_exactly_the_new_glyphs() {
    /// What stands before the placeholder on its line, it, and what stands after.
    const LINE: [&str; 3] = ["Say ", "{x}", " here"];
    let glyphs_of = |text: &str| glyphs(WHOLE, text);
    let shows = |page: &mut PageBuilder, font: &str, text: &str, x: f64| {
        let glyphs = glyphs_of(text);
        let glyphs = glyphs.iter().map(|(id, text)| Glyph { id: *id, text });
        let glyphs: Vec<Glyph<'_>> = glyphs.collect();
        assert!(page.glyphs(font.as_bytes(), 16.0, x, 60.0, &glyphs));
    };
    let ends = |text: &str, x: f64| -> f64 {
        x + text.chars().map(|c| width(WHOLE, c)).sum::<f64>() * 16.0
    };
    let after = ends(&LINE[..2].concat(), 20.0);
    for (font, value) in [
        ("F0", "yonder"),
        ("C0", "yonder"),
        ("F0", "\u{3B1}r\u{3B2} \u{3B3}"),
        ("C0", "\u{3B1}r\u{3B2} \u{3B3}"),
    ] {
        let label = format!("{value} in {font}");
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
        assert!(builder.add_cid_font(b"C0", b"LiberationSans", WHOLE));
        builder.add_page(400.0, 100.0, |page| match font {
            "F0" => page.text(b"F0", 16.0, 20.0, 60.0, &LINE.concat()),
            _ => shows(page, font, &LINE.concat(), 20.0),
        });
        let was = authored(&label, builder.finish());
        let mut editor = was.editor();
        let held = |editor: &DocumentEditor| {
            let program = program(editor, 0, font.as_bytes());
            tinker_pdf_font::glyphs_kept(&program, WHOLE).expect("it is cut from the face")
        };
        let (fonts, old) = (fonts(&editor, 0), held(&editor));
        let needs: BTreeSet<u16> = glyphs_of(value).iter().map(|(id, _)| *id).collect();
        let new: BTreeSet<u16> = needs.difference(&old).copied().collect();
        assert_eq!(new.len(), 3, "{label}");

        let page = read(&editor, 0);
        let values = [Placeholder::new(LINE[1], value)];
        let made = replace_placeholders(&mut editor, &page, &values, &[metrics(WHOLE)]);
        let made = made.expect("it is replaced");
        assert_eq!(made.warnings, [], "{label}");
        let is = saved(&label, &editor);
        let editor = is.editor();
        assert_eq!(held(&editor), &old | &new, "{label}");
        assert_eq!(text_edit_support::fonts(&editor, 0), fonts, "{label}");
        let reads = format!("{}{value}{}", LINE[0], LINE[2]);
        assert_eq!(text(&is, 0).trim(), reads, "{label}");

        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"LiberationSans", WHOLE));
        builder.add_page(400.0, 100.0, |page| {
            shows(page, "C0", LINE[0], 20.0);
            shows(page, "C0", value, ends(LINE[0], 20.0));
            shows(page, "C0", LINE[2], after);
        });
        draws_as(&label, &is, &builder.finish());
    }
}

/// **Letters that join are gained as they are drawn**: in the shapes they have beside
/// one another, which are glyphs no character has, and no others. A character that says
/// how the ones beside it join draws nothing and is read back.
#[test]
fn letters_that_join_are_gained_in_the_shapes_they_have() {
    /// What is read before the placeholder, it, and what is read after.
    const LINE: [&str; 3] = [
        "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645} ",
        "\u{627}\u{644}\u{645}\u{633}\u{62A}\u{642}\u{628}\u{644}\u{64A}\u{629}",
        " \u{639}\u{644}\u{64A}\u{643}\u{645}",
    ];
    let face: &[u8] = &ARABIC;
    let sfnt = Sfnt::parse(face).expect("the face reads");
    let wide = |text: &str| -> f64 {
        let runs = itemize(
            text,
            &bidi::Paragraph::new(text, BaseDirection::RightToLeft),
        );
        let runs = runs.iter().map(|run| {
            let shaped = Shaper::new(&sfnt).shape(text, run);
            let advances = shaped
                .glyphs()
                .iter()
                .map(|glyph| f64::from(glyph.x_advance));
            advances.sum::<f64>() / f64::from(shaped.units_per_em())
        });
        runs.sum::<f64>() * 20.0
    };
    let drawn = |runs: &[(f64, &str)]| -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"NotoSansArabic", face));
        let mut content = Vec::new();
        for (x, text) in runs {
            let run = Run {
                font: b"C0",
                shaper: Shaper::new(&sfnt),
                size: 20.0,
                matrix: [1.0, 0.0, 0.0, 1.0, *x, 40.0],
                text,
                direction: BaseDirection::RightToLeft,
                colour: None,
            };
            assert!(write_run(&mut builder, &mut content, &run));
        }
        builder.add_page(400.0, 100.0, |page| page.raw(&content));
        builder.finish()
    };
    // From the left: what is read last, the placeholder, and what is read first.
    let [begins, placeholder, ends] = LINE;
    let (right, first) = (20.0 + wide(ends) + wide(placeholder), 20.0);
    let bytes = drawn(&[(first, &LINE.concat())]);
    for value in [
        "\u{645}\u{62D}\u{645}\u{62F}",
        "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645}",
    ] {
        let mut editor = authored(value, bytes.clone()).editor();
        let held = |editor: &DocumentEditor| {
            let program = program(editor, 0, b"C0");
            tinker_pdf_font::glyphs_kept(&program, face).expect("it is cut from the face")
        };
        let old = held(&editor);
        let needs: BTreeSet<u16> = glyphs(face, value).iter().map(|(id, _)| *id).collect();
        assert!(!needs.is_subset(&old), "{value}");
        let page = read(&editor, 0);
        let values = [Placeholder::new(placeholder, value)];
        let made = replace_placeholders(&mut editor, &page, &values, &[metrics(face)]);
        let made = made.expect("it is replaced");
        assert_eq!((made.count(0), &made.warnings[..]), (1, &[][..]), "{value}");
        let is = saved(value, &editor);
        assert_eq!(held(&is.editor()), &old | &needs, "{value}");
        assert_eq!(text(&is, 0).trim(), [begins, value, ends].concat());
        let built = [(first, ends), (right - wide(value), value), (right, begins)];
        draws_as(value, &is, &drawn(&built));
    }
}

/// The exit criterion of ED-02.7: **a character that neither its run's font nor a face
/// handed over has is shown in the fallback face the build carries for it, and by its name
/// where it carries none**. The text reads back whole in both builds, what the font can gain
/// is shown in it, and what is shown in another is told.
#[test]
fn missing_glyphs_fall_back() {
    const TEXT: &str = "Ten \u{3B1}\u{3B2} and \u{6F22}\u{5B57} or \u{E001}.";
    let run = ObjectId::from(0);
    let not_drawn = |text: &str| FaceWarning::NotDrawn {
        object: run.clone(),
        text: text.into(),
    };
    let ideographs = match cfg!(feature = "bundled-fonts") {
        true => FaceWarning::Fallback {
            object: run.clone(),
            text: "\u{6F22}\u{5B57}".into(),
            face: "SourceHanSansCN-Regular".into(),
        },
        false => not_drawn("\u{6F22}\u{5B57}"),
    };
    let warnings = [ideographs, not_drawn("\u{E001}")];
    for font in ["F0", "C0"] {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
        assert!(builder.add_cid_font(b"C0", b"LiberationSans", WHOLE));
        builder.add_page(400.0, 100.0, |page| {
            for (text, y) in [("Ten and a few more", 60.0), ("Another line", 30.0)] {
                let glyphs = glyphs(WHOLE, text);
                let glyphs = glyphs.iter().map(|(id, text)| Glyph { id: *id, text });
                match font {
                    "F0" => page.text(b"F0", 16.0, 20.0, y, text),
                    _ => {
                        let glyphs: Vec<Glyph<'_>> = glyphs.collect();
                        assert!(page.glyphs(b"C0", 16.0, 20.0, y, &glyphs));
                    }
                }
            }
        });
        let was = authored(font, builder.finish());
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let edits = [Edit::Text {
            object: run.clone(),
            text: TEXT.into(),
        }];
        // In the codes the font has and no other there is no way to show it.
        let refused = apply(&mut editor, &page, &edits).expect_err("it has no such code");
        assert!(
            matches!(
                &refused,
                EditError::NoCode {
                    character: '\u{3B1}',
                    ..
                }
            ),
            "{font}: {refused}"
        );
        let edited = apply_with_faces(&mut editor, &page, &edits, &[metrics(WHOLE)]);
        let edited = edited.expect("whatever a text says is shown");
        assert_eq!(edited.warnings, warnings, "{font}");

        let is = saved(font, &editor);
        assert_eq!(text(&is, 0), format!("{TEXT}\nAnother line\n"), "{font}");
        let (glyphs, before) = (shown(&is, 0), shown(&was, 0));
        for glyph in &glyphs {
            let falls = matches!(&*glyph.text, "\u{6F22}" | "\u{5B57}" | "\u{E001}");
            assert_eq!(glyph.font != font.as_bytes(), falls, "{font}: {glyph:?}");
        }
        // It begins where the run did, and the line under it is as it was.
        let (first, second) = (&glyphs[0], glyphs.len() - "Another line".len());
        assert_eq!(first.at, before[0].at, "{font}");
        let under = before.len() - "Another line".len();
        for (is, was) in glyphs[second..].iter().zip(&before[under..]) {
            assert_eq!(
                (&is.text, is.at, is.to),
                (&was.text, was.at, was.to),
                "{font}"
            );
        }
    }
}

/// Asserts page 0 of `document` shows `lines` and nothing else, each in `/F0` at 10 points and
/// 12 under the one before, from 300 on down: what each says, where it begins and how much
/// wider than the face has it each of its spaces is. All of it is inside `area`, by where its
/// glyphs stand and by what is drawn.
#[track_caller]
fn assert_set(document: &Document, lines: &[(String, f64, f64)], area: &Quad) {
    let (x0, y0, x1, y1) = area.bounds();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    let mut glyphs = text_edit_support::seen(document, 0).into_iter();
    for (at, (line, begins, each)) in lines.iter().enumerate() {
        let y = 300.0 - 12.0 * at as f64;
        let mut x = *begins;
        for c in line.chars() {
            let wide = width(&SANS, c) * 10.0;
            if c == ' ' {
                x += wide + each;
                continue;
            }
            let glyph = glyphs.next().expect("another glyph");
            assert_eq!(glyph.text, c.to_string(), "{line}");
            let (from, to) = (glyph.at, glyph.to);
            assert!(
                near(from.0, x) && near(to.0, x + wide),
                "{line}: {glyph:?}, {x}"
            );
            assert!(near(from.1, y - 2.0), "{line}: {glyph:?}, {y}");
            assert!(
                from.0 >= x0 - 1e-4 && to.0 <= x1 + 1e-4,
                "{line}: {glyph:?}"
            );
            x += wide;
        }
    }
    assert_eq!(glyphs.next(), None);

    // And so does what is drawn: a point is a pixel.
    let [picture, _] = text_edit_support::pictures(document, 0);
    let (mut inked, height) = (0, f64::from(picture.height));
    for (x, y) in (0..picture.height).flat_map(|y| (0..picture.width).map(move |x| (x, y))) {
        if render_support::pixel(&picture, x, y) != (255, 255, 255) {
            inked += 1;
            let (x, y) = (f64::from(x), height - f64::from(y));
            let inside = x + 1.0 >= x0 && x <= x1 && y >= y0 && y - 1.0 <= y1;
            assert!(inside, "ink at {x} {y}, outside of {area:?}");
        }
    }
    assert!(inked > 0);
}

/// The exit criterion of ED-02.8: a longer text and a shorter one in the place of a
/// paragraph's, on the left of its box, on the right and in the middle of it, break into
/// lines whose ink lies inside the box, each glyph where the widths of the face have it.
#[test]
fn a_reflowed_paragraph_stays_in_its_box() {
    const TEXT: &str = "A paragraph set by hand goes on over several lines, and each of them \
        ends where the next word would not fit, but the last, which is short.";
    const LONGER: &str = "A longer paragraph set by hand goes on over several lines, and each \
        one of them ends where the next word would not fit, but the last, which is less short.";
    const SHORTER: &str = "A paragraph goes on over lines, and each ends where the next word \
        would not fit, but the last, which is short.";
    let aligned = [
        (Alignment::Left, 0.0),
        (Alignment::Center, 0.5),
        (Alignment::Right, 1.0),
    ];
    for (alignment, before) in aligned {
        // Where a line begins between two edges.
        let begins = |(from, to): (f64, f64), line: &str| {
            let left = to - from - wide(line, "F0", 10.0);
            from + before * left
        };
        let (document, page) = page("a paragraph of five lines", |page| {
            page.tagged(b"P", |page| {
                for (line, y) in broken(TEXT, |_| 150.0)
                    .iter()
                    .zip([300, 288, 276, 264, 252])
                {
                    let x = begins((60.0, 210.0), line);
                    page.raw(format!("BT /F0 10 Tf {x} {y} Td ({line}) Tj ET").as_bytes());
                }
            });
        });
        let [paragraph] = page.paragraphs() else {
            panic!("one paragraph and not {}", page.paragraphs().len());
        };
        assert_eq!((&*paragraph.text, paragraph.alignment), (TEXT, alignment));
        let (x0, _, x1, _) = paragraph.area.bounds();

        for says in [LONGER, SHORTER] {
            let is = reworded("a paragraph reworded", &document, &[(0, says)]);
            let lines = broken(says, |_| x1 - x0).into_iter();
            let lines = lines.map(|line| {
                let begins = begins((x0, x1), &line);
                (line, begins, 0.0)
            });
            let lines: Vec<(String, f64, f64)> = lines.collect();
            assert!(lines.len() <= paragraph.lines.len(), "{lines:?}");
            assert_set(&is, &lines, &paragraph.area);

            let again = read(&is.editor(), 0);
            let [paragraph] = again.paragraphs() else {
                panic!("one paragraph and not {}", again.paragraphs().len());
            };
            assert_eq!(paragraph.text, says);
            assert_eq!(paragraph.alignment, alignment, "{says}");
        }
    }
}

/// The exit criterion of ED-02.9: in the place of a justified paragraph's text a longer one,
/// a shorter one and one of other words stand in lines each of which but the last begins and
/// ends at the edges of the box, its spaces as much wider as that takes, and the last begins
/// there with the spaces it has by itself.
#[test]
fn justified_lines_fill_the_box() {
    const TEXT: &str = "A paragraph set by hand goes on over several lines, and each of them \
        ends where the next word would not fit, but the last, which is short.";
    const LONGER: &str = "A longer paragraph set by hand goes on over several lines, and each \
        one of them ends where the next word would not fit, but the last, which is less short.";
    const SHORTER: &str = "A paragraph goes on over lines, and each ends where the next word \
        would not fit, but the last, which is short.";
    const OTHER: &str = "Quite other words in their place say nothing at all of a paragraph or \
        what is in it: only how wide they are matters here.";
    // Each line with where it begins and how much wider each space of it is.
    let filled = |text: &str| -> Vec<(String, f64, f64)> {
        let lines = broken(text, |_| 150.0);
        let last = lines.len() - 1;
        let lines = lines.into_iter().enumerate().map(|(at, line)| {
            let left = 150.0 - wide(&line, "F0", 10.0);
            let each = if at < last {
                left / line.matches(' ').count() as f64
            } else {
                0.0
            };
            (line, 60.0, each)
        });
        lines.collect()
    };
    let (document, page) = page("a justified paragraph", |page| {
        page.tagged(b"P", |page| {
            for ((line, x, each), y) in filled(TEXT).iter().zip([300, 288, 276, 264, 252]) {
                let shown = format!("BT /F0 10 Tf {each} Tw {x} {y} Td ({line}) Tj ET");
                page.raw(shown.as_bytes());
            }
        });
    });
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph and not {}", page.paragraphs().len());
    };
    assert_eq!(
        (&*paragraph.text, paragraph.alignment),
        (TEXT, Alignment::Justify)
    );
    let (x0, _, x1, _) = paragraph.area.bounds();
    assert!((x0 - 60.0).abs() < 1e-6 && (x1 - 210.0).abs() < 1e-6);

    for says in [LONGER, SHORTER, OTHER] {
        let is = reworded("a paragraph reworded", &document, &[(0, says)]);
        let lines = filled(says);
        assert!((3..=5).contains(&lines.len()), "{lines:?}");
        assert_set(&is, &lines, &paragraph.area);

        let again = read(&is.editor(), 0);
        let [paragraph] = again.paragraphs() else {
            panic!("one paragraph and not {}", again.paragraphs().len());
        };
        assert_eq!(paragraph.text, says);
        assert_eq!(paragraph.alignment, Alignment::Justify, "{says}");
        let space = paragraph.word_spacing.expect("it has words");
        assert!((space - wide(" ", "F0", 10.0)).abs() < 1e-4, "{space}");
        for (line, (text, ..)) in paragraph.lines.iter().zip(&lines) {
            assert_eq!(line.text.trim_end(), text);
        }
    }
}

/// What the elements of the first page of `document` right inside its `Document` read as,
/// in the order of the tree: each with its type, and all that is inside it. All the page
/// shows is of one.
#[track_caller]
fn elements(document: &Document) -> Vec<(String, String)> {
    let tree = document.structure().expect("a structure tree");
    let page = document.page(0).expect("the page").text();
    let read = tree.text_for_page(0, &page);
    assert_eq!((read.orphans, read.unmarked), (0, 0));
    assert_eq!((tree.warnings, read.warnings), (vec![], vec![]));
    let mut out: Vec<(String, String)> = Vec::new();
    for node in read.nodes {
        let goes_on = |last: &&mut (String, String)| node.depth > 1 || last.0 == node.raw_type;
        match out.last_mut().filter(goes_on) {
            Some((_, says)) => says.push_str(&node.text),
            None => out.push((node.raw_type, node.text)),
        }
    }
    out
}

/// The exit criterion of ED-02.10: a paragraph of a tagged page given another text is
/// extracted as that, and so is the element that claims it, whether its glyphs say what it
/// reads as, the element does or a sequence in it. Every other element's text is what it
/// was, and every run is of the sequence it was drawn under.
#[test]
fn an_edited_paragraph_keeps_its_structure() {
    let heading = |text| [(text, "F1", 14.0, None)];
    let (document, page) = page("a tagged page", |page| {
        page.tagged(b"H1", |page| {
            draw(page, (40.0, 370.0), 16.0, &[&heading("Of a span")])
        });
        page.tagged(b"P", |page| {
            let lines: [&[Piece]; 3] = [
                &[
                    ("What a ", "F0", 12.0, None),
                    ("span", "F1", 12.0, Some("Span")),
                    (" shows is in its ", "F0", 12.0, None),
                ],
                &[("line, and what the lines ", "F0", 12.0, None)],
                &[("show is in the paragraph.", "F0", 12.0, None)],
            ];
            draw(page, (40.0, 340.0), 14.0, &lines);
        });
        page.tagged(b"H2", |page| {
            draw(page, (40.0, 280.0), 16.0, &[&heading("Of an element")])
        });
        let says = Tag::new(b"P").actual_text("An element says what its lines do.");
        page.tagged_with(&says, |page| {
            let lines: [&[Piece]; 2] = [
                &[("An element says what ", "F0", 12.0, None)],
                &[("its lines do.", "F0", 12.0, None)],
            ];
            draw(page, (40.0, 250.0), 14.0, &lines);
        });
        page.tagged(b"H3", |page| {
            draw(page, (40.0, 200.0), 16.0, &[&heading("Of a sequence")])
        });
        page.tagged(b"P", |page| {
            draw(
                page,
                (40.0, 170.0),
                14.0,
                &[&[("A sequence says ", "F0", 12.0, None)]],
            );
            assert!(page.begin_stated("office"));
            let x = 40.0 + wide("A sequence says ", "F0", 12.0);
            draw(page, (x, 170.0), 14.0, &[&[("0ff1ce", "F0", 12.0, None)]]);
            assert!(page.end_stated());
            let x = x + wide("0ff1ce", "F0", 12.0);
            draw(page, (x, 170.0), 14.0, &[&[(" for ", "F0", 12.0, None)]]);
            let last: &[Piece] = &[("what it shows otherwise.", "F0", 12.0, None)];
            draw(page, (40.0, 156.0), 14.0, &[last]);
        });
        page.tagged(b"H4", |page| {
            draw(page, (40.0, 100.0), 16.0, &[&heading("The end")])
        });
    });
    let was = elements(&document);
    let by_type: Vec<(&str, &str)> = was.iter().map(|(kind, says)| (&**kind, &**says)).collect();
    assert_eq!(
        by_type,
        [
            ("H1", "Of a span"),
            (
                "P",
                "What a span shows is in its line, and what the lines show is in the paragraph."
            ),
            ("H2", "Of an element"),
            ("P", "An element says what its lines do."),
            ("H3", "Of a sequence"),
            ("P", "A sequence says office for what it shows otherwise."),
            ("H4", "The end"),
        ]
    );
    let read_as = |of: &[(String, String)]| -> Vec<String> {
        of.iter().map(|(_, says)| says.clone()).collect()
    };
    assert_eq!(texts(page.paragraphs()), read_as(&was));
    // The sequences each paragraph's runs are of.
    let marked = |page: &PageObjects| -> Vec<BTreeSet<Option<u32>>> {
        let paragraphs = page.paragraphs().iter();
        let marked = paragraphs.map(|paragraph| {
            let runs = paragraph.lines.iter().flat_map(|line| &line.runs);
            runs.map(|run| run.mcid).collect()
        });
        marked.collect()
    };
    let held = marked(&page);
    let count = |document: &Document| {
        let tree = document.structure().expect("a structure tree");
        (tree.element_count(), tree.content_count())
    };

    let edits = [
        (
            1,
            "What a link shows is in its line, and what they show is in it.",
        ),
        (
            1,
            "Other words in as many lines as there were before, of a span too.",
        ),
        (3, "An element says what they do."),
        (3, "It says something else."),
        (5, "A sequence says office for what it draws."),
        (5, "A sequence says house for what it shows otherwise."),
        (5, "None says anything."),
    ];
    for (index, says) in edits {
        let is = reworded("a tagged page edited", &document, &[(index, says)]);
        let mut expected = was.clone();
        expected[index].1 = says.to_owned();
        assert_eq!(elements(&is), expected);
        assert_eq!(count(&is), count(&document));
        assert_eq!(tight(&text(&is, 0)), tight(&read_as(&expected).concat()));

        let page = read(&is.editor(), 0);
        assert_eq!(texts(page.paragraphs()), read_as(&expected));
        for (at, (own, before)) in marked(&page).iter().zip(&held).enumerate() {
            assert!(!own.is_empty() && own.is_subset(before), "{says}: {own:?}");
            assert!(at == index || own == before, "{says}: {own:?}");
        }
    }
}

/// **A run is given a text as it reads**, whichever way it is drawn: one that reads from
/// the right ends where the run did, one in a column goes down from where that began, and
/// a run asked for in another font says there what it said. What it says already is no
/// change.
#[test]
fn a_run_is_given_a_text_as_it_reads() {
    const PEACE: &str = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";
    const WORLD: &str = "\u{5E2}\u{5D5}\u{5DC}\u{5DD} 24 \u{5D8}\u{5D5}\u{5D1}";
    let backwards = |text: &str| -> String { text.chars().rev().collect() };
    let page = |shown: &[&str]| {
        let mut builder = builder();
        builder.add_page(400.0, 200.0, |page| {
            for (text, y) in shown.iter().zip([150.0, 110.0, 70.0]) {
                assert!(page.glyphs(b"C0", 20.0, 200.0, y, &in_glyphs(text)));
            }
        });
        builder.finish()
    };
    let turned = page(&[&backwards(PEACE), "Left (and right)"]);
    authored("a page of two runs", &turned);
    let of = |text: &str, index: usize| Edit::Text {
        object: ObjectId::from(index),
        text: text.into(),
    };
    let edited = |bytes: &[u8], edits: &[Edit]| {
        let mut editor = open(bytes).editor();
        let page = read(&editor, 0);
        let edited = apply_with_faces(&mut editor, &page, edits, &[]);
        let edited = edited.expect("the run is edited");
        assert_eq!(edited.warnings, []);
        (
            edited.applied.written.is_empty(),
            saved("a run given a text", &editor),
        )
    };
    let ends = |document: &Document, index: usize| -> (f64, f64) {
        let shown = shown(document, 0);
        let own = shown
            .iter()
            .filter(|glyph| glyph.object == ObjectId::from(index));
        let places = own.map(|glyph| (glyph.at.0, glyph.to.0));
        places
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .expect("the run shows something")
    };

    let (_, is) = edited(&turned, &[of(WORLD, 0)]);
    assert_eq!(text(&is, 0), format!("{WORLD}\nLeft (and right)\n"));
    let (was, now) = (ends(&open(&turned), 0), ends(&is, 0));
    assert!(
        (now.1 - was.1).abs() < 1e-9,
        "it ends at {} and not {}",
        now.1,
        was.1
    );
    let long: f64 = WORLD.chars().map(|c| width(&SANS, c)).sum::<f64>() * 20.0;
    assert!((now.1 - now.0 - long).abs() < 1e-9);

    // What it reads as already, whatever order it is drawn in.
    let same = [of(PEACE, 0), of("Left (and right)", 1)];
    assert!(edited(&turned, &same).0);
    // The same letters read the other way are another text.
    let (none, is) = edited(&turned, &[of(&backwards(PEACE), 0)]);
    assert!(!none);
    assert!(text(&is, 0).starts_with(&backwards(PEACE)));

    // In a font of one byte a code, which has none for a Hebrew letter until then.
    let font = Edit::Font {
        object: ObjectId::from(0),
        font: b"F0".to_vec(),
        size: None,
    };
    let (_, is) = edited(&turned, &[font]);
    assert_eq!(text(&is, 0), format!("{PEACE}\nLeft (and right)\n"));
    assert_eq!(ends(&is, 0), was);
    let fonts = shown(&is, 0).into_iter().map(|glyph| glyph.font);
    assert_eq!(
        fonts.take(PEACE.chars().count()).collect::<BTreeSet<_>>(),
        [b"F0".to_vec()].into()
    );

    // Moved as well, to be drawn after the line it was drawn before.
    let moved = Edit::Move {
        object: ObjectId::from(0),
        before: ObjectId::from(2),
    };
    let (_, is) = edited(&turned, &[of("Right", 0), moved]);
    assert_eq!(text(&is, 0), "Left (and right)\nRight\n");
    assert_eq!(shown(&is, 0)[0].text, "L");

    // And none at all takes it off.
    let (_, is) = edited(&turned, &[of("", 0)]);
    assert_eq!(text(&is, 0), "Left (and right)\n");

    let column = down(&page(&["Up", "Down"]));
    let (_, is) = edited(&column, &[of("On", 0)]);
    let (was, now) = (shown(&open(&column), 0), shown(&is, 0));
    let says: Vec<&str> = now.iter().map(|glyph| &*glyph.text).collect();
    assert_eq!(says, ["O", "n", "D", "o", "w", "n"]);
    for (now, was) in now.iter().zip(&was) {
        assert_eq!(now.at.1, was.at.1, "{now:?}");
    }
}
