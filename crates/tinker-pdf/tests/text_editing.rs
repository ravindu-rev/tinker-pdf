//! A page's text read and edited as paragraphs (`docs/design/text-editing.md`):
//! the lines a box of the page holds, as one text.

use tinker_pdf::page_objects::{ObjectId, ObjectKind, PageObjects, Paragraph};
use tinker_pdf::{Alignment, Document, DocumentBuilder, PageBuilder, Quad, Tag, WritingMode};

mod content_grammar_support;
mod render_support;
mod text_edit_support;
mod written_support;
use text_edit_support::{builder, content, down, in_glyphs, open, read, width, BOLD, SANS};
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
        ]
    );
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
    fn set(lines: &[Line<'_>]) -> Paragraph {
        let (_, page) = page("a paragraph set", |page| {
            page.tagged(b"P", |page| {
                for (line, (x, text, end)) in lines.iter().enumerate() {
                    let y = 300 - 12 * line;
                    let words: Vec<&str> = text.split(' ').collect();
                    let room = end.map_or(0.0, |end| end - x - wide(text, "F0", 10.0));
                    let each = room / (words.len() - 1).max(1) as f64;
                    // As `Tw`, and by a number for the whole space.
                    if line % 2 == 0 {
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
    let full = Some(260.0);
    let right = |text: &str| 260.0 - wide(text, "F0", 10.0);
    let centred = |text: &str| 160.0 - wide(text, "F0", 10.0) / 2.0;
    use Alignment::{Center, Justify, Left, Right};
    let cases: [(&str, &[Line<'_>], Alignment); 13] = [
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
    for (what, lines, alignment) in cases {
        let paragraph = set(lines);
        assert_eq!(paragraph.alignment, alignment, "{what}");
        assert!((paragraph.leading - 12.0).abs() < 1e-9, "{what}");
        // A space, and what the line that is stretched the least adds to it.
        let added = |(x, text, end): &(f64, &str, Option<f64>)| {
            let room = end.map_or(0.0, |end| end - x - wide(text, "F0", 10.0));
            room / text.matches(' ').count() as f64
        };
        let least = lines.iter().map(added).fold(f64::INFINITY, f64::min);
        let space = paragraph.word_spacing.expect("it has words");
        let expected = wide(" ", "F0", 10.0) + least;
        assert!((space - expected).abs() < 1e-6, "{what}: {space}");
    }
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
