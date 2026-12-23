//! Paragraphs of a page given other texts (`docs/design/text-editing.md`): what that
//! changes of the page, and what stays where it was.

use tinker_pdf::page_objects::{edit_paragraphs, EditError, ParagraphEdit};
use tinker_pdf::{Document, FormXObject, WriteOptions};

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use embed_support::Face;
use text_edit_support::{content, read, reworded, saved, seen, text, width, SANS};
use written_support::authored;

/// A line of a paragraph: what it reads as, where it begins and the height of its baseline,
/// both to a thousandth of a point.
type Line = (String, f64, f64);

/// Lines one under another, 12 points apart from 300 on down: each with where it begins.
fn from_300(lines: &[(&str, f64)]) -> Vec<Line> {
    let lines = lines.iter().zip(0..);
    let lines = lines.map(|((text, x), at)| ((*text).to_owned(), *x, 300.0 - 12.0 * f64::from(at)));
    lines.collect()
}

/// The lines of the paragraph at `index` of the first page of `document`, all of 10 points.
#[track_caller]
fn lines(document: &Document, index: usize) -> Vec<Line> {
    let page = read(&document.editor(), 0);
    let paragraph = page.paragraphs().get(index).expect("a paragraph");
    let rounded = |at: f64| (at * 1e3).round() / 1e3;
    let lines = paragraph.lines.iter().map(|line| {
        let (x, y) = line.area.ll;
        let text = line.text.trim_end().to_owned();
        (text, rounded(x), rounded(y + 2.0))
    });
    lines.collect()
}

/// The width of `text` in `/F0` at 10 points.
fn wide(text: &str) -> f64 {
    text.chars().map(|c| width(&SANS, c) * 10.0).sum()
}

/// A page whose content is `shown`, all of it in one `P`: with the fonts of
/// [`text_edit_support::builder`]; `/F2`, which has small letters and no space; and `/F3`,
/// whose codes `1` and `2` are pictures that stand for nothing.
#[track_caller]
fn tagged(label: &str, shown: &str) -> Document {
    let mut builder = text_edit_support::builder();
    let face = Face::covering("Letters", "abcdefghijklmnopqrstuvwxyz.,-", 500);
    assert!(builder.add_embedded_font(b"F2", b"Letters", &face.truetype()));
    let pictures = ["picture.one", "picture.two"];
    assert!(builder.add_named_font(b"F3", b"Symbols", b'1', &pictures, &[600, 600]));
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| page.raw(shown.as_bytes()));
    });
    authored(label, builder.finish())
}

/// The same, each of `lines` in `/F0` at 10 points, a line under another from 300 on down.
#[track_caller]
fn tagged_lines(label: &str, lines: &[(&str, f64)]) -> Document {
    let shown = from_300(lines).into_iter();
    let shown = shown.map(|(text, x, y)| format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET\n"));
    tagged(label, &shown.collect::<String>())
}

/// **What stays the same is shown by the operators that showed it**: a word with the
/// numbers between its letters, and a run no word of which changes or moves by its very
/// bytes.
#[test]
fn what_stays_the_same_is_shown_as_it_was() {
    const UNDER: &str = "0 -12 Td [(over T) 110 (wo lines or) -278 (three.)] TJ ET";
    let was = tagged(
        "a kerned line",
        &format!(
            "BT /F0 10 Tf 1 0 0 1 60 300 Tm \
             [(AV) 70 (ery kerned line) 30 (, which )-20(goes on)] TJ {UNDER}"
        ),
    );
    let text = "AVery kerned line, that goes on over Two lines or three.";
    let is = reworded("a word of it changed", &was, &[(0, text)]);
    let shown = content(&is, 0);
    let line = "[(AV) 70 (ery kerned line) 30 (, ) (that) ( ) (goes on)] TJ";
    assert!(shown.contains(line), "{shown}");
    assert!(shown.contains(UNDER), "{shown}");
    assert_eq!(
        lines(&is, 0),
        from_300(&[
            ("AVery kerned line, that goes on", 60.0),
            ("over Two lines or three.", 60.0)
        ])
    );
}

/// **The words after a change go to other lines only as far as they have to**: from where
/// all that follows stands as it did, it is not written, and what goes to another line
/// whole is moved there as it is.
#[test]
fn what_follows_a_change_stands_where_it_can() {
    let was = tagged_lines(
        "a paragraph of five lines",
        &[
            ("The first line of a paragraph", 72.0),
            ("that goes on over a few of its", 60.0),
            ("own, each with as much as it", 60.0),
            ("holds, and then one that ends", 60.0),
            ("it all.", 60.0),
        ],
    );
    let own = lines(&was, 0);
    let runs = |document: &Document| -> Vec<String> {
        let content = content(document, 0);
        content.split("BT ").skip(1).map(str::to_owned).collect()
    };

    // The words of two lines find their places on those two.
    let is = reworded(
        "a longer word",
        &was,
        &[(
            0,
            "The first line of a paragraph that goes on across a few of its own, each with as \
             much as it holds, and then one that ends it all.",
        )],
    );
    let moved = [
        own[0].clone(),
        ("that goes on across a few of".into(), 60.0, 288.0),
        ("its own, each with as much as".into(), 60.0, 276.0),
        ("it holds, and then one that".into(), 60.0, 264.0),
        ("ends it all.".into(), 60.0, 252.0),
    ];
    assert_eq!(lines(&is, 0), moved);
    assert_eq!(runs(&is)[0], runs(&was)[0]);

    let is = reworded(
        "a word less",
        &was,
        &[(
            0,
            "The first line of a paragraph that goes on over its own, each with as much as it \
             holds, and then one that ends it all.",
        )],
    );
    assert_eq!(lines(&is, 0)[1].0, "that goes on over its own,");
    assert_eq!(runs(&is)[0], runs(&was)[0]);

    // A line that comes in between has the ones after it moved down as they are.
    let is = reworded(
        "a line more",
        &was,
        &[(
            0,
            "The first line of a paragraph\nand another line put in after it\nthat goes on over \
             a few of its own, each with as much as it holds, and then one that ends it all.",
        )],
    );
    let mut down = own.clone();
    down.insert(1, ("and another line put in after it".into(), 60.0, 288.0));
    for (_, _, y) in &mut down[2..] {
        *y -= 12.0;
    }
    assert_eq!(lines(&is, 0), down);
    let glyphs = |document: &Document, y: f64| -> Vec<(String, f64)> {
        let glyphs = seen(document, 0).into_iter();
        let on = glyphs.filter(|glyph| (glyph.at.1 + 2.0 - y).abs() < 1e-3);
        on.map(|glyph| (glyph.text, glyph.at.0)).collect()
    };
    for y in [288.0, 276.0, 264.0, 252.0] {
        assert_eq!(glyphs(&is, y - 12.0), glyphs(&was, y), "{y}");
    }

    // The first of them keeps where it begins, and so does the paragraph.
    let is = reworded("one line", &was, &[(0, "All of it.")]);
    assert_eq!(lines(&is, 0), from_300(&[("All of it.", 72.0)]));
}

/// A line that ended though the next two words had room on it ends there still, and so
/// does one before a line feed the text is given; every other goes as far as it can.
#[test]
fn a_line_that_ends_by_itself_does_so_still() {
    let was = tagged_lines(
        "an address",
        &[
            ("A. Person", 60.0),
            ("12 Some Street", 60.0),
            ("Anytown, somewhere in the country", 60.0),
        ],
    );
    let edited = |text: &str| lines(&reworded("an address", &was, &[(0, text)]), 0);
    let last = "Anytown, somewhere in the country";
    assert_eq!(
        edited(&format!("Another P. Person 12 Some Street {last}")),
        from_300(&[
            ("Another P. Person", 60.0),
            ("12 Some Street", 60.0),
            (last, 60.0)
        ])
    );
    assert_eq!(
        edited(&format!("A. Person 1284 Another Street {last}")),
        from_300(&[
            ("A. Person", 60.0),
            ("1284 Another Street", 60.0),
            (last, 60.0)
        ])
    );
    // The last word of a line gone, it ends after the one before.
    assert_eq!(
        edited(&format!("A. 12 Some Street {last}")),
        from_300(&[("A.", 60.0), ("12 Some Street", 60.0), (last, 60.0)])
    );
    assert_eq!(
        edited(&format!("A. Person {last}")),
        from_300(&[("A. Person", 60.0), (last, 60.0)])
    );
    assert_eq!(
        edited(&format!("A. Person\nc/o B. Person\n12 Some Street {last}")),
        from_300(&[
            ("A. Person", 60.0),
            ("c/o B. Person", 60.0),
            ("12 Some Street", 60.0),
            (last, 60.0)
        ])
    );
    // A line of nothing between two.
    assert_eq!(
        edited("A. Person\n\nAnytown"),
        [
            ("A. Person".into(), 60.0, 300.0),
            ("Anytown".into(), 60.0, 276.0)
        ]
    );
}

/// **A word is parted at a soft hyphen where a line ends in it and nowhere else**: one that
/// was parted is whole on a line that holds it, and another is where it has to be.
#[test]
fn a_word_is_parted_where_a_line_ends_in_it() {
    let was = tagged_lines(
        "a word in two",
        &[
            ("A line that ends in a hyphen-", 60.0),
            ("ated word, and goes on over", 60.0),
            ("another line or two.", 60.0),
        ],
    );
    let edited = |text: &str| {
        let is = reworded("a word in two", &was, &[(0, text)]);
        let hyphens = seen(&is, 0).into_iter();
        let hyphens = hyphens.filter(|glyph| matches!(&*glyph.text, "-" | "\u{AD}"));
        (lines(&is, 0), hyphens.count())
    };
    let own = "A line that ends in a hyphen\u{AD}ated word, and goes on over another line or two.";
    assert_eq!(
        edited(&own.replace("another", "some other")).0[..2],
        lines(&was, 0)[..2]
    );
    let (whole, hyphens) = edited(&own.replace("that ends", "ends"));
    assert_eq!((&*whole[0].0, hyphens), ("A line ends in a hyphenated", 0));
    let (parted, hyphens) = edited(&own.replace("hyphen\u{AD}ated", "unex\u{AD}pected"));
    assert_eq!(
        parted,
        from_300(&[
            ("A line that ends in a unex\u{AD}", 60.0),
            ("pected word, and goes on", 60.0),
            ("over another line or two.", 60.0)
        ])
    );
    assert_eq!(hyphens, 1);
}

/// What stands before a paragraph and says nothing stays, the text after it where it was;
/// and what comes after a wide space stands where it did, as long as there is room.
#[test]
fn a_bullet_and_a_tab_stay_where_they_are() {
    let bullet = tagged(
        "an item of a list",
        "BT /F3 10 Tf 60 300 Td (1) Tj ET BT /F0 10 Tf 75 300 Td (An item of a list that goes on) \
         Tj 0 -12 Td (over a line or two, and which) Tj 0 -12 Td (has a bullet before it.) Tj ET",
    );
    let edited = |text: &str| {
        let is = reworded("an item of a list", &bullet, &[(0, text)]);
        let first = shown_at(&is, 0);
        let text = seen(&is, 0).into_iter().next().expect("a letter").at.0;
        assert_eq!(first, 60.0, "the bullet");
        (text, lines(&is, 0))
    };
    let own =
        "An item of a list that goes on over a line or two, and which has a bullet before it.";
    assert_eq!(read(&bullet.editor(), 0).paragraphs()[0].text, own);
    let (first, set) = edited(&own.replacen("item", "act", 1));
    assert_eq!(first, 75.0);
    assert_eq!(set[1..], lines(&bullet, 0)[1..]);
    let (first, set) = edited(&own.replacen("An item", "Another item that is", 1));
    assert_eq!(first, 75.0);
    assert_eq!(set[1].1, 75.0);
    assert_eq!(edited("One item.").0, 75.0);

    let label = tagged(
        "a value after its label",
        "BT /F1 10 Tf 60 300 Td (Name:) Tj /F0 10 Tf 60 0 Td (A value that goes on) Tj \
         0 -12 Td (over a line or two) Tj 0 -12 Td (after its label.) Tj ET",
    );
    let after = "value that goes on over a line or two after its label.";
    let edited = |text: &str| {
        let is = reworded("a value after its label", &label, &[(0, text)]);
        let glyphs = seen(&is, 0);
        let bold = glyphs.iter().filter(|glyph| glyph.font == b"F1");
        let bold: String = bold.map(|glyph| &*glyph.text).collect();
        let value = glyphs.iter().find(|glyph| glyph.font == b"F0");
        (bold, value.expect("a letter").at.0)
    };
    assert_eq!(
        edited(&format!("Name: One {after}")),
        ("Name:".into(), 120.0)
    );
    assert_eq!(
        edited(&format!("First name: One {after}")),
        ("Firstname:".into(), 120.0)
    );
    // It goes on where there is none left.
    let (bold, value) = edited(&format!("The whole family name: A {after}"));
    assert_eq!(bold, "Thewholefamilyname:");
    let wide: f64 = "The whole family name:"
        .chars()
        .map(|c| width(&text_edit_support::BOLD, c) * 10.0)
        .sum();
    assert!(value > 60.0 + wide && value < 65.0 + wide, "{value}");
}

/// Where the first glyph of page `index` of `document` begins.
fn shown_at(document: &Document, index: u32) -> f64 {
    text_edit_support::shown(document, index)[0].at.0
}

/// **A font that has no space has none shown**: the words of a text in it stand apart, as
/// those of the paragraph did.
#[test]
fn words_that_stand_apart_go_on_to() {
    let was = tagged(
        "no spaces",
        "BT /F2 10 Tf 60 300 Td [(some) -300 (words) -300 (that) -300 (stand)] TJ \
         0 -12 Td [(apart,) -300 (and) -300 (more) -300 (of)] TJ 0 -12 Td [(them.)] TJ ET",
    );
    let is = reworded(
        "no spaces",
        &was,
        &[(0, "some words that stand well apart, and more of them.")],
    );
    let glyphs = text_edit_support::shown(&is, 0);
    assert!(glyphs
        .iter()
        .all(|glyph| glyph.font == b"F2" && glyph.text != " "));
    assert_eq!(
        lines(&is, 0),
        from_300(&[
            ("some words that stand", 60.0),
            ("well apart, and more", 60.0),
            ("of them.", 60.0)
        ])
    );
    // `well` is four letters of 5 points, and the next word 3 on.
    let on = glyphs
        .iter()
        .filter(|glyph| (glyph.at.1 - 286.0).abs() < 1e-3);
    let mut on: Vec<f64> = on.map(|glyph| glyph.at.0).collect();
    on.sort_by(f64::total_cmp);
    assert!((on[4] - 83.0).abs() < 1e-3, "{on:?}");
}

/// A paragraph that is to say nothing is taken off, its element left with nothing on the
/// page; what it says already is no change; of two texts for one the later is taken; and
/// there is no paragraph past the last.
#[test]
fn a_paragraph_is_named_by_its_place() {
    let mut builder = text_edit_support::builder();
    builder.add_page(400.0, 400.0, |page| {
        for (text, y) in [("The first of two", 300), ("The second of them", 260)] {
            page.tagged(b"P", |page| {
                page.raw(format!("BT /F0 10 Tf 60 {y} Td ({text}) Tj ET").as_bytes());
            });
        }
    });
    let was = authored("two paragraphs", builder.finish());
    let is = reworded("one gone", &was, &[(0, "")]);
    assert_eq!(text(&is, 0), "The second of them\n");
    assert_eq!(content(&is, 0).matches(" BDC").count(), 2);
    let is = reworded("one said twice", &was, &[(1, "Not this"), (1, "The other")]);
    assert_eq!(text(&is, 0), "The first of two\nThe other\n");

    let mut editor = was.editor();
    let page = read(&editor, 0);
    let same = [ParagraphEdit::new(0, "The first of two")];
    let edited = edit_paragraphs(&mut editor, &page, &same, &[]).expect("there is one");
    assert!(edited.applied.written.is_empty());
    let none = [
        ParagraphEdit::new(0, "Another"),
        ParagraphEdit::new(2, "A third"),
    ];
    let refused = edit_paragraphs(&mut editor, &page, &none, &[]).expect_err("there are two");
    assert!(matches!(
        refused,
        EditError::NoSuchParagraph { paragraph: 2 }
    ));
    assert_eq!(refused.to_string(), "the page has no paragraph 2");
    let options = WriteOptions::default();
    assert_eq!(editor.save(&options), was.editor().save(&options));
}

/// Each new character is set as the one it stands for, whatever that is set in; and text
/// that is turned, spread and raised is set anew by what does so.
#[test]
fn new_text_is_set_as_what_it_stands_for() {
    let was = tagged(
        "a bold word",
        "BT /F0 10 Tf 60 300 Td (Some text with a ) Tj /F1 10 Tf (bold) Tj /F0 10 Tf \
         ( word in it) Tj 0 -12 Td (that goes on to the next line) Tj 0 -12 Td \
         (and ends there.) Tj ET",
    );
    let own = "Some text with a bold word in it that goes on to the next line and ends there.";
    let bold = |text: &str| -> String {
        let is = reworded("a bold word", &was, &[(0, text)]);
        assert_eq!(read(&is.editor(), 0).paragraphs()[0].text, text);
        let glyphs = seen(&is, 0).into_iter();
        let bold = glyphs.filter(|glyph| glyph.font == b"F1");
        bold.map(|glyph| glyph.text).collect()
    };
    assert_eq!(
        bold(&own.replace("bold", "bolder and bigger")),
        "bolderandbigger"
    );
    assert_eq!(bold(&own.replace("bold ", "")), "");
    assert_eq!(bold(&own.replace("with a bold", "of many a bold")), "bold");

    // The matrix has 10 units to the em, 6 points each way of it as far as it turns.
    let turned = tagged(
        "a turned text",
        "q 0.8 0.6 -0.6 0.8 100 100 cm BT /F0 5 Tf 2 0 0 2 10 100 Tm 0.2 Tc 0.7 Tw 90 Tz 1 Ts \
         (Text that is turned) Tj 0 -6 Td (and set with spacing) Tj ET Q",
    );
    let is = reworded(
        "a turned text",
        &turned,
        &[(0, "Text that is set with spacing")],
    );
    let glyphs = seen_along(&is, (0.8, 0.6));
    // 9.4.4: each glyph is moved on by its width and the spacings, by the scaling.
    let mut x = 10.0;
    let mut expected = Vec::new();
    for c in "Text that is set with".chars() {
        let word = if c == ' ' { 0.7 } else { 0.0 };
        if c != ' ' {
            expected.push((c.to_string(), x));
        }
        x += (width(&SANS, c) * 5.0 + 0.2 + word) * 0.9 * 2.0;
    }
    assert_eq!(glyphs.len(), expected.len());
    for ((text, along), (c, x)) in glyphs.iter().zip(&expected) {
        assert_eq!(text, c);
        assert!((along - x).abs() < 1e-3, "{text} at {along}, not {x}");
    }
}

/// The glyphs of the first line of page 0 of `document`, which goes the way `(x, y)` from
/// 100, 100, each with how far along that it begins.
fn seen_along(document: &Document, (x, y): (f64, f64)) -> Vec<(String, f64)> {
    let glyphs = text_edit_support::shown(document, 0).into_iter();
    let glyphs = glyphs.filter(|glyph| !glyph.text.trim().is_empty());
    let along = |(a, b): (f64, f64)| (a - 100.0) * x + (b - 100.0) * y;
    let across = |(a, b): (f64, f64)| (b - 100.0) * x - (a - 100.0) * y;
    let mut glyphs: Vec<(String, f64, f64)> = glyphs
        .map(|glyph| (glyph.text.clone(), along(glyph.at), across(glyph.at)))
        .collect();
    let top = glyphs.iter().map(|(_, _, across)| *across);
    let top = top.fold(f64::NEG_INFINITY, f64::max);
    glyphs.retain(|(_, _, across)| (top - across).abs() < 1.0);
    glyphs.sort_by(|a, b| a.1.total_cmp(&b.1));
    glyphs.into_iter().map(|(text, x, _)| (text, x)).collect()
}

/// A paragraph a form draws is edited in the form, and only where it is drawn: the other
/// drawing of it says what it did.
#[test]
fn a_paragraph_of_a_form_is_edited_there() {
    let mut builder = text_edit_support::builder();
    let form = FormXObject {
        bbox: [0.0, 0.0, 200.0, 100.0],
        matrix: None,
        group: None,
        content: b"BT /F0 10 Tf 10 50 Td (A form has a text of) Tj 0 -12 Td \
                   (its own, on two lines.) Tj ET",
    };
    builder.add_form(b"X0", &form);
    builder.add_page(400.0, 400.0, |page| {
        page.raw(b"q 1 0 0 1 50 200 cm /X0 Do Q q 1 0 0 1 50 100 cm /X0 Do Q");
    });
    let was = authored("a form drawn twice", builder.finish());
    let says = |document: &Document| -> Vec<String> {
        let page = read(&document.editor(), 0);
        let texts = page.paragraphs().iter().map(|one| one.text.clone());
        texts.collect()
    };
    let own = "A form has a text of its own, on two lines.";
    assert_eq!(says(&was), [own, own]);
    let new = own.replace("a text", "text");
    let is = reworded("a form drawn twice", &was, &[(1, &new)]);
    assert_eq!(says(&is), [own, &new]);
    assert_eq!(lines(&is, 0), lines(&was, 0));
    // Both in one list, each says its own.
    let is = reworded(
        "a form drawn twice",
        &was,
        &[(0, "One."), (1, "And another.")],
    );
    assert_eq!(says(&is), ["One.", "And another."]);
}

/// Numbers that follow from each other as if by chance.
struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % end
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// Operators that show `line`, a line of 10 points, in one of the ways there are.
    fn shown(&mut self, line: &str) -> String {
        let escaped = |text: &str| text.replace('(', "\\(").replace(')', "\\)");
        match self.below(4) {
            0 => format!("({}) Tj", escaped(line)),
            // Word by word, in one face or the other.
            1 => {
                let words = line.split_inclusive(' ').map(|word| {
                    let font = self.one(&["F0", "F1"]);
                    format!("/{font} 10 Tf ({}) Tj ", escaped(word))
                });
                words.collect()
            }
            // A letter at a time, each moved a little.
            2 => {
                let letters = line.chars().map(|c| {
                    let by = self.one(&[0, 20, -15]);
                    format!("({}) {by} ", escaped(&c.to_string()))
                });
                format!("[{}] TJ", letters.collect::<String>())
            }
            // No spaces, but as far apart as they are wide.
            _ => {
                let words = line.split(' ').map(|word| format!("({})", escaped(word)));
                format!("[{}] TJ", words.collect::<Vec<_>>().join(" -278 "))
            }
        }
    }
}

const WORDS: [&str; 24] = [
    "a",
    "an",
    "of",
    "it",
    "the",
    "and",
    "with",
    "word",
    "words",
    "Name:",
    "line",
    "lines",
    "(that)",
    "quite",
    "longer",
    "than",
    "another,",
    "well-known",
    "either/or",
    "end.",
    "hyphen\u{AD}ated",
    "42",
    "3.14",
    "paragraph",
];

/// `words` in lines no wider than `measure`, a word parted at its soft hyphen where one
/// ends there.
fn broken(words: &[&str], measure: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in words {
        let whole = word.replace('\u{AD}', "");
        let fits = |line: &str, more: &str| wide(&format!("{line} {more}")) <= measure;
        let parts = word.split_once('\u{AD}');
        match (lines.last_mut(), parts) {
            (Some(line), _) if fits(line, &whole) => *line += &format!(" {whole}"),
            (Some(line), Some((head, rest))) if fits(line, &format!("{head}-")) => {
                *line += &format!(" {head}-");
                lines.push(rest.to_owned());
            }
            _ => lines.push(whole),
        }
    }
    lines
}

/// **Whatever a paragraph says and however it is shown, what is changed of it reads back**,
/// and its lines stay in its box: texts of any words, on the left, the right or in the
/// middle, words of which come, go and change.
#[test]
fn any_change_reads_back() {
    for seed in 0..64 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let count = 3 + chance.below(40);
        let words: Vec<&str> = (0..count).map(|_| chance.one(&WORDS)).collect();
        let measure = chance.one(&[90.0, 140.0, 200.0]);
        let align = chance.one(&[0.0, 0.0, 0.5, 1.0]);
        let mut shown = String::new();
        for (at, line) in broken(&words, measure).iter().enumerate() {
            let x = 60.0 + align * (measure - wide(line));
            let y = 380.0 - 12.0 * at as f64;
            let line = chance.shown(line);
            shown += &format!("BT /F0 10 Tf {x} {y} Td {line} ET\n");
        }
        let was = tagged("words by chance", &shown);
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let [paragraph] = page.paragraphs() else {
            panic!("{seed}: one paragraph");
        };
        let mut new: Vec<&str> = paragraph.text.split(' ').collect();
        for _ in 0..1 + chance.below(4) {
            let at = chance.below(new.len().max(1));
            match chance.below(3) {
                0 if new.len() > 1 => drop(new.remove(at)),
                1 => new.insert(at, chance.one(&WORDS)),
                _ => new[at] = chance.one(&WORDS),
            }
        }
        let new = new.join(" ");
        let edited = edit_paragraphs(&mut editor, &page, &[ParagraphEdit::new(0, &*new)], &[]);
        edited.unwrap_or_else(|refused| panic!("{seed}: {refused}"));
        let is = saved("words by chance", &editor);

        let is = read(&is.editor(), 0);
        let [edited] = is.paragraphs() else {
            panic!("{seed}: one paragraph");
        };
        // A hyphen a line ends in reads as one that is there for that alone.
        let plain = |text: &str| text.replace('\u{AD}', "").replace("well-", "well");
        assert_eq!(plain(&edited.text), plain(&new), "{seed}");
        let (x0, _, x1, _) = paragraph.area.bounds();
        for line in &edited.lines {
            let (from, _, to, _) = line.area.bounds();
            let inside = from > x0 - 1e-3 && to < x1 + 1e-3;
            let is_word = !line.text.trim().contains(' ');
            assert!(
                inside || is_word,
                "{seed}: {line:?}, outside of {x0} to {x1}"
            );
        }
    }
}
