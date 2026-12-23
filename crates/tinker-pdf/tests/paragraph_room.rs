//! The room a paragraph has for another text (`docs/design/text-editing.md`, "What fits"):
//! the box it stands in, an area it is given beside that, and what the clips it is drawn
//! under leave of either; and that a text there is no room for changes nothing.

use tinker_pdf::page_objects::{edit_paragraphs, EditError, ObjectId, ParagraphEdit};
use tinker_pdf::{Document, FormXObject, Quad, WriteMode, WriteOptions};

mod content_grammar_support;
mod render_support;
mod text_edit_support;
mod written_support;
use text_edit_support::{
    builder, content, down, draws_as, in_glyphs, longer, page_of, read, saved, width, SANS,
};
use written_support::authored;

/// A paragraph of three lines, the widest of which is 143.96 points wide at 10 points.
const OWN: [&str; 3] = [
    "Every paragraph has a box of its",
    "own, and a text that is put in its",
    "place goes no further than that.",
];

/// What makes it three lines longer.
const MORE: &str = "Nothing of it is drawn below, where something else may stand.";
const MORE_LINES: [&str; 3] = [
    "Nothing of it is drawn below,",
    "where something else may",
    "stand.",
];

/// How far into its box a line stands that leaves so much of it.
type Into = fn(f64) -> f64;

/// How far a line that goes from the one place to the other is from where it should be.
type Off = fn((f64, f64)) -> f64;

/// The width of `text` in `/F0` at 10 points.
fn wide(text: &str) -> f64 {
    text.chars().map(|c| width(&SANS, c) * 10.0).sum()
}

/// Shows `lines` in `/F0` at 10 points, 12 points apart from 300 on down, each as far into a
/// box from 60 on as `into` has it by the room it leaves of 143.96 points.
fn set(lines: &[&str], into: impl Fn(f64) -> f64) -> String {
    let lines = lines.iter().zip(0..).map(|(text, at)| {
        let (x, y) = (60.0 + into(143.96 - wide(text)), 300 - 12 * at);
        format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET\n")
    });
    lines.collect()
}

/// A page that draws `shown`, all of it in one `P`.
#[track_caller]
fn tagged(label: &str, shown: &str) -> Document {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| page.raw(shown.as_bytes()));
    });
    authored(label, builder.finish())
}

/// The lines of the first paragraph of `document`, each with how high its baseline is, to a
/// thousandth of a point.
#[track_caller]
fn lines(document: &Document) -> Vec<(String, f64)> {
    let page = read(&document.editor(), 0);
    let lines = page.paragraphs()[0].lines.iter().map(|line| {
        let (_, y, _, _) = line.area.bounds();
        let y = ((y + 2.0) * 1e3).round() / 1e3;
        (line.text.trim_end().to_owned(), y)
    });
    lines.collect()
}

/// `texts` as lines 12 points apart from 300 on down.
fn from_300(texts: &[&str]) -> Vec<(String, f64)> {
    let lines = texts.iter().zip(0..);
    let lines = lines.map(|(text, at)| ((*text).to_owned(), 300.0 - 12.0 * f64::from(at)));
    lines.collect()
}

/// What `edits` are refused with on the first page of `document`, which stays what it was: as
/// it is read, and to the last byte of what is saved.
#[track_caller]
fn refused(label: &str, document: &Document, edits: &[ParagraphEdit]) -> EditError {
    let mut editor = document.editor();
    let page = read(&editor, 0);
    let refused = edit_paragraphs(&mut editor, &page, edits, &[]);
    let refused = refused.expect_err(label);
    assert!(!editor.is_dirty(), "{label}");
    let again = read(&editor, 0);
    assert_eq!(again.paragraphs(), page.paragraphs(), "{label}");
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let own = document.editor().save(&options);
        assert!(editor.save(&options) == own, "{label}: another file");
    }
    refused
}

/// `document` with `edit` made of its first page, saved both ways.
#[track_caller]
fn given(label: &str, document: &Document, edit: ParagraphEdit) -> Document {
    let mut editor = document.editor();
    let page = read(&editor, 0);
    let edited = edit_paragraphs(&mut editor, &page, &[edit], &[]);
    let edited = edited.unwrap_or_else(|refused| panic!("{label}: {refused}"));
    assert_eq!(edited.warnings, [], "{label}");
    saved(label, &editor)
}

/// The edit that has the first paragraph say `text`.
fn say(text: &str) -> ParagraphEdit {
    ParagraphEdit::new(0, text)
}

/// The refusal of the paragraph at `paragraph` for `lines`.
fn overflow(paragraph: usize, lines: &[&str]) -> EditError {
    EditError::Overflow {
        paragraph,
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

/// Lines of Hebrew that end at 150.34, each from there on back, and 12 points apart.
#[track_caller]
fn hebrew(label: &str, lines: &[&str]) -> Document {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| {
            for (line, at) in lines.iter().zip(0..) {
                let drawn: String = line.chars().rev().collect();
                let x = 150.34 - wide(line);
                let y = 300.0 - 12.0 * f64::from(at);
                assert!(page.glyphs(b"C0", 10.0, x, y, &in_glyphs(&drawn)));
            }
        });
    });
    authored(label, builder.finish())
}

/// Columns of letters from 300 on down and 16 points apart, from 300 on to the left.
#[track_caller]
fn columns(label: &str, columns: &[&str]) -> Document {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| {
            for (column, at) in columns.iter().zip(0..) {
                let x = 300.0 - 16.0 * f64::from(at);
                assert!(page.glyphs(b"C0", 10.0, x, 300.0, &in_glyphs(column)));
            }
        });
    });
    authored(label, down(&builder.finish()))
}

/// **A text there is no room for is refused with the lines of it that are out of the box, and
/// changes nothing**, whichever way the paragraph is set and goes: too long by a line or by
/// several, for a longer word in the middle of it or a line put in between; or with a word
/// that is wider than the box. A list with such an edit in it changes nothing at all.
#[test]
fn overflow_is_refused_and_changes_nothing() {
    let own = OWN.join(" ");
    let longer = format!("{own} {MORE}");
    let taller = own.replace("a box", "a rectangular box");
    let between = format!("{}\nput in between\n{} {}", OWN[0], OWN[1], OWN[2]);
    let sides: [(&str, Into); 3] = [
        ("from the left", |_| 0.0),
        ("to the right", |left| left),
        ("about the middle", |left| left / 2.0),
    ];
    for (label, into) in sides {
        let was = tagged(label, &set(&OWN, into));
        let given = |text: &str| refused(label, &was, &[say(text)]);
        assert_eq!(given(&longer), overflow(0, &MORE_LINES), "{label}");
        let last = ["goes no further than that."];
        assert_eq!(given(&taller), overflow(0, &last), "{label}");
        assert_eq!(given(&between), overflow(0, &OWN[2..]), "{label}");
        let shown = given(&longer).to_string();
        assert_eq!(shown, "paragraph 0 has no room for 3 lines of its text");
    }

    // One no element claims, and one of a single line.
    let was = authored("not tagged", page_of(&[&set(&OWN, |_| 0.0)]));
    let is = refused("not tagged", &was, &[say(&longer)]);
    assert_eq!(is, overflow(0, &MORE_LINES));
    let was = tagged("a word", &set(&["A box"], |_| 0.0));
    let is = refused("words below", &was, &[say("A larger box")]);
    assert_eq!(is, overflow(0, &["larger", "box"]));
    let is = refused("a wide word", &was, &[say("Incomprehensibility")]);
    assert_eq!(is, overflow(0, &["Incomprehensibility"]));

    // The other two ways a line may go.
    let own = ["כל פסקה יש לה תיבה", "משלה וטקסט שמושם", "במקומה נשאר בה"];
    let was = hebrew("from the right", &own);
    let more = "ולא יוצא ממנה כלל";
    let text = format!("{} {more}", own.join(" "));
    let is = refused("from the right", &was, &[say(&text)]);
    assert_eq!(is, overflow(0, &[more]));
    let was = columns("down", &["a text goes", "down its", "columns"]);
    let text = "a text goes down its columns and no further";
    let is = refused("down", &was, &[say(text)]);
    assert_eq!(is, overflow(0, &["no further"]));

    // Two paragraphs, an edit of the first of which there is room for.
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        for (at, (_, into)) in sides[..2].iter().enumerate() {
            let shown = set(&OWN, into);
            page.tagged(b"P", |page| {
                page.raw(format!("q 1 0 0 1 0 {} cm\n{shown}Q\n", -60 * at as i32).as_bytes());
            });
        }
    });
    let was = authored("two paragraphs", builder.finish());
    let fits = say(&OWN.join(" ").replace("Every", "Each"));
    let edits = [fits, ParagraphEdit::new(1, longer)];
    let is = refused("two paragraphs", &was, &edits);
    assert_eq!(is, overflow(1, &MORE_LINES));
}

/// **A justified text is set as tight as any line of the paragraph is before it is refused**,
/// where it takes a line less by that.
#[test]
fn a_justified_text_is_set_tight_before_it_is_refused() {
    let own = [
        "The first line of a filled text is set",
        "as close as the words on it can be,",
        "and one below takes the rest.",
    ];
    // From 60 to 210, the second with narrower spaces than are by themselves.
    let shown = own.iter().zip(0..).map(|(text, at)| {
        let each = match at {
            2 => 0.0,
            _ => (150.0 - wide(text)) / text.matches(' ').count() as f64,
        };
        let y = 300 - 12 * at;
        format!("BT /F0 10 Tf {each} Tw 60 {y} Td ({text}) Tj ET\n")
    });
    let was = tagged("a filled text", &shown.collect::<String>());
    let text = own.join(" ").replace("first", "second");
    let is = given("a longer word", &was, say(&text));
    let anew = [
        "The second line of a filled text is",
        "set as close as the words on it can",
        "be, and one below takes the rest.",
    ];
    assert_eq!(lines(&is), from_300(&anew));
    let page = read(&is.editor(), 0);
    for line in &page.paragraphs()[0].lines[..2] {
        let (from, _, to, _) = line.area.bounds();
        assert!(
            (from - 60.0).abs() < 1e-3 && (to - 210.0).abs() < 1e-3,
            "{line:?}"
        );
    }
    let more = "Nothing goes below.";
    let is = refused("a line more", &was, &[say(&format!("{text} {more}"))]);
    assert_eq!(is, overflow(0, &[more]));
}

/// **A text goes on in the area it is given**, on lines as far apart as its own, and is refused
/// for those that are out of that as well. An area that has no room beside or below the
/// paragraph's box takes nothing from it.
#[test]
fn a_text_goes_on_in_the_area_it_is_given() {
    let was = tagged("three lines", &set(&OWN, |_| 0.0));
    let text = format!("{} {MORE}", OWN.join(" "));
    let page = read(&was.editor(), 0);
    let own = &page.paragraphs()[0];

    let is = given("room for three", &was, say(&text).in_area(longer(own, 3.0)));
    let all: Vec<&str> = OWN.into_iter().chain(MORE_LINES).collect();
    assert_eq!(lines(&is), from_300(&all));
    let two = say(&text).in_area(longer(own, 2.0));
    let is = refused("room for two", &was, &[two]);
    assert_eq!(is, overflow(0, &MORE_LINES[2..]));

    let area = |x0: f64, y0: f64, x1: f64, y1: f64| Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    };
    // Inside of the box, above it, beside it, and of no width at all.
    let others = [
        area(100.0, 290.0, 120.0, 300.0),
        area(60.0, 320.0, 204.0, 380.0),
        area(210.0, 200.0, 390.0, 308.0),
        area(60.0, 200.0, 60.0, 308.0),
    ];
    for other in others {
        let fits = OWN.join(" ").replace("Every", "Each");
        let is = given("a shorter word", &was, say(&fits).in_area(other));
        let first = OWN[0].replace("Every", "Each");
        assert_eq!(lines(&is), from_300(&[&first, OWN[1], OWN[2]]), "{other:?}");
        let is = refused("no more room", &was, &[say(&text).in_area(other)]);
        assert_eq!(is, overflow(0, &MORE_LINES), "{other:?}");
    }

    // The words of a single line say nothing of how wide it may be, and an area does.
    let was = tagged("one line", &set(&["A box"], |_| 0.0));
    let wider = "A larger box of its own";
    let line = area(60.0, 298.0, 204.0, 308.0);
    let is = given("one line", &was, say(wider).in_area(line));
    assert_eq!(lines(&is), from_300(&[wider]));
    let text = format!("{wider}, which is one line long");
    let is = refused("one line", &was, &[say(&text).in_area(line)]);
    assert_eq!(is, overflow(0, &["one line long"]));
}

/// **The lines of a paragraph go no further in an area than its own could have** for the words
/// that stand at their beginnings to stand there and not on the line before, on whichever side
/// they are flush.
#[test]
fn lines_go_as_far_as_the_words_on_them_let_them() {
    let area = Quad {
        ul: (0.0, 310.0),
        ur: (400.0, 310.0),
        ll: (0.0, 200.0),
        lr: (400.0, 200.0),
    };
    let text = OWN
        .join(" ")
        .replace("Every paragraph", "Each one of the paragraphs");
    let anew = [
        "Each one of the paragraphs has a",
        "box of its own, and a text that is put",
        "in its place goes no further than that.",
    ];
    let sides: [(&str, Into, Off); 3] = [
        ("from the left", |_| 0.0, |(from, _)| from - 60.0),
        ("to the right", |left| left, |(_, to)| to - 203.96),
        (
            "about the middle",
            |left| left / 2.0,
            |(from, to)| (from + to) / 2.0 - 131.98,
        ),
    ];
    for (label, into, off) in sides {
        let was = tagged(label, &set(&OWN, into));
        let is = given(label, &was, say(&text).in_area(area));
        assert_eq!(lines(&is), from_300(&anew), "{label}");
        for line in &read(&is.editor(), 0).paragraphs()[0].lines {
            let (from, _, to, _) = line.area.bounds();
            assert!(off((from, to)).abs() < 1e-3, "{label}: {from} to {to}");
        }
    }
}

/// An area goes with the lines: of a paragraph that is turned, one that goes from the right,
/// and one that goes down columns, it has the next lines where those go on.
#[test]
fn an_area_is_beside_the_lines_whichever_way_they_go() {
    let turned = format!("q 0 1 -1 0 400 0 cm\n{}Q\n", set(&OWN, |_| 0.0));
    let was = tagged("turned", &turned);
    let page = read(&was.editor(), 0);
    let area = longer(&page.paragraphs()[0], 3.0);
    let text = format!("{} {MORE}", OWN.join(" "));
    let is = given("turned", &was, say(&text).in_area(area));
    let page = read(&is.editor(), 0);
    let texts = |lines: &[tinker_pdf::page_objects::ParagraphLine]| -> Vec<String> {
        let texts = lines.iter().map(|line| line.text.trim_end().to_owned());
        texts.collect()
    };
    let lines = &page.paragraphs()[0].lines;
    assert_eq!(texts(lines), [&OWN[..], &MORE_LINES].concat());
    for (line, at) in lines.iter().zip(0..) {
        let (x0, y0, _, _) = line.area.bounds();
        assert!((y0 - 60.0).abs() < 1e-3, "{line:?}");
        let x = 400.0 - 308.0 + 12.0 * f64::from(at);
        assert!((x0 - x).abs() < 1e-3, "{line:?}");
    }

    let own = ["כל פסקה יש לה תיבה", "משלה וטקסט שמושם", "במקומה נשאר בה"];
    let was = hebrew("from the right", &own);
    let page = read(&was.editor(), 0);
    let area = longer(&page.paragraphs()[0], 1.0);
    let more = "ולא יוצא ממנה כלל";
    let text = format!("{} {more}", own.join(" "));
    let is = given("from the right", &was, say(&text).in_area(area));
    let page = read(&is.editor(), 0);
    let lines = &page.paragraphs()[0].lines;
    assert_eq!(texts(lines), [&own[..], &[more]].concat());
    let (_, y, to, _) = lines[3].area.bounds();
    assert!((to - 150.34).abs() < 1e-3 && (y - 262.0).abs() < 1e-3);

    let was = columns("down", &["a text goes", "down its", "columns"]);
    let page = read(&was.editor(), 0);
    let area = longer(&page.paragraphs()[0], 1.0);
    let text = "a text goes down its columns and no further";
    let is = given("down", &was, say(text).in_area(area));
    let page = read(&is.editor(), 0);
    let lines = &page.paragraphs()[0].lines;
    let anew = ["a text goes", "down its", "columns and", "no further"];
    assert_eq!(texts(lines), anew);
    let (x0, _, x1, y1) = lines[3].area.bounds();
    let middle = (x0 + x1) / 2.0;
    assert!((middle - 252.0).abs() < 1e-3 && (y1 - 300.0).abs() < 1e-3);
}

/// `document` draws the same as with no clip at all: none cuts anything it shows.
#[track_caller]
fn is_whole(label: &str, document: &Document) {
    let shown = content(document, 0);
    assert!(shown.contains(" W"), "{label}: {shown}");
    let bare = shown.replace(" W* n", " n").replace(" W n", " n");
    draws_as(label, document, &page_of(&[&bare]));
}

/// **What a clip the paragraph is drawn under would cut is refused**, whichever shape that has
/// and however many there are; and what it does not is drawn, in any of them.
#[test]
fn what_a_clip_would_cut_is_refused() {
    let shown = set(&OWN, |_| 0.0);
    let text = format!("{} {MORE}", OWN.join(" "));
    // Round the paragraph's middle, with the magic number of a quarter of a circle.
    let round = |r: f64| {
        let (x, y, k) = (132.0, 280.0, 0.552_284_75 * r);
        format!(
            "{} {y} m {} {} {} {} {x} {} c {} {} {} {} {} {y} c {} {} {} {} {x} {} c {} {} {} {} \
             {} {y} c h W n",
            x + r,
            x + r,
            y + k,
            x + k,
            y + r,
            y + r,
            x - k,
            y + r,
            x - r,
            y + k,
            x - r,
            x - r,
            y - k,
            x - k,
            y - r,
            y - r,
            x + k,
            y - r,
            x + r,
            y - k,
            x + r,
        )
    };
    let holds = [
        "0 0 400 400 re W n".to_owned(),
        "-200 0 m 600 0 l 130 600 l h W n".to_owned(),
        round(100.0),
        // Gone round twice, one part above another, and once with a hole beside the text.
        "0 0 400 400 re 60 240 100 20 re W n".to_owned(),
        "0 0 400 400 re -100 500 m 500 -100 l 500 500 l h W n".to_owned(),
        "0 0 400 270 re 0 270 400 130 re W n".to_owned(),
        "0 0 400 400 re 210 240 100 20 re W* n".to_owned(),
        "0 0 400 400 re W n 10 200 300 200 re W n".to_owned(),
    ];
    let cuts = [
        "0 270 400 100 re W n".to_owned(),
        "0 239 400 100 re W n".to_owned(),
        // Its side goes through the last lines.
        "400 400 m -400 400 l 200 230 l h W n".to_owned(),
        round(80.0),
        "0 0 400 400 re 60 240 100 20 re W* n".to_owned(),
        "0 0 400 400 re -100 500 m 500 500 l 500 -100 l h W n".to_owned(),
        "0 0 400 250 re 0 270 400 130 re W n".to_owned(),
        "0 250 400 100 re W n 0 0 400 400 re W n".to_owned(),
        "0 0 400 400 re W n 0 250 400 100 re W n".to_owned(),
        // The outlines of a text, which are not looked at.
        "BT 7 Tr /F1 900 Tf 0 0 Td (M) Tj ET".to_owned(),
    ];
    let page = |clip: &str| {
        let mut builder = builder();
        builder.add_page(400.0, 400.0, |page| {
            page.raw(format!("q {clip}\n0 Tr\n").as_bytes());
            page.tagged(b"P", |page| page.raw(shown.as_bytes()));
            page.raw(b"Q\n");
        });
        authored(clip, builder.finish())
    };
    let edit = |was: &Document| {
        let page = read(&was.editor(), 0);
        say(&text).in_area(longer(&page.paragraphs()[0], 3.0))
    };
    let all: Vec<&str> = OWN.into_iter().chain(MORE_LINES).collect();
    for clip in &holds {
        let was = page(clip);
        let is = given(clip, &was, edit(&was));
        assert_eq!(lines(&is), from_300(&all), "{clip}");
        is_whole(clip, &is);
    }
    // As tall as the lines of it are, and as wide as the widest; a letter may go on a little
    // past that.
    let clip = "60 238 143.96 70 re W n";
    let was = page(clip);
    let is = given(clip, &was, edit(&was));
    assert_eq!(lines(&is), from_300(&all), "{clip}");
    for clip in &cuts {
        let was = page(clip);
        let is = refused(clip, &was, &[edit(&was)]);
        let EditError::CutByClip { object } = is else {
            panic!("{clip}: {is}");
        };
        // By the last of its runs, whose words what is new comes after.
        let page = read(&was.editor(), 0);
        let last = page.paragraphs()[0].lines[2].runs[0].object.clone();
        assert_eq!(object, last, "{clip}");
        assert_eq!(
            EditError::CutByClip { object }.to_string(),
            format!("a clip would cut what object {last} is to show")
        );
        // What stands inside goes there still.
        let fits = OWN.join(" ").replace("Every", "Each");
        let is = given(clip, &was, say(&fits));
        assert_eq!(lines(&is)[1..], from_300(&OWN)[1..], "{clip}");
    }

    // The box of a form is a clip like any other (8.10.2).
    for (bottom, is_cut) in [(200.0, false), (250.0, true)] {
        let mut builder = builder();
        let form = FormXObject {
            bbox: [0.0, bottom, 400.0, 400.0],
            matrix: None,
            group: None,
            content: shown.as_bytes(),
        };
        assert!(builder.add_form(b"X0", &form));
        builder.add_page(400.0, 400.0, |page| page.raw(b"/X0 Do\n"));
        let was = authored("a form", builder.finish());
        if is_cut {
            let is = refused("a form", &was, &[edit(&was)]);
            let of_form =
                matches!(&is, EditError::CutByClip { object } if object.parent().is_some());
            assert!(of_form, "{is}");
        } else {
            let is = given("a form", &was, edit(&was));
            assert_eq!(lines(&is), from_300(&all));
        }
    }
}

/// **A clip cuts no more of a new text than it did of the old**: one tighter than the boxes of
/// its letters is no reason to refuse it, nor is one that a line of it went on past already.
#[test]
fn a_clip_cuts_as_much_as_it_did() {
    // From the feet of the letters to their heads.
    let was = tagged(
        "a tight clip",
        &format!("q 60 299 200 8 re W n\n{}Q\n", set(&[OWN[0]], |_| 0.0)),
    );
    let text = "Each paragraph has a box of its";
    let is = given("a tight clip", &was, say(text));
    assert_eq!(lines(&is), from_300(&[text]));

    let was = tagged(
        "a line that is cut",
        &format!("q 60 290 100 30 re W n\n{}Q\n", set(&[OWN[0]], |_| 0.0)),
    );
    let is = given("a line that is cut", &was, say(text));
    assert_eq!(lines(&is), from_300(&[text]));
    let page = read(&was.editor(), 0);
    let mut area = page.paragraphs()[0].area;
    (area.ur.0, area.lr.0) = (260.0, 260.0);
    let more = format!("{} own", OWN[0]);
    let is = refused("cut further on", &was, &[say(&more).in_area(area)]);
    let object = page.paragraphs()[0].lines[0].runs[0].object.clone();
    assert_eq!(is, EditError::CutByClip { object });
}

/// **A word is shown by a run whose clip has room for it** where that of the run it was shown
/// by has none, as in a file with a clip of its own round each line: each word there is to be
/// seen is.
#[test]
fn a_word_is_shown_where_a_clip_leaves_it_room() {
    let clipped = |own: &[&str]| -> String {
        let lines = own.iter().zip(0..).map(|(text, at)| {
            let y = 300 - 12 * at;
            let clip = format!("q 55 {} 160 12 re W n", y - 3);
            format!("{clip} BT /F0 10 Tf 60 {y} Td ({text}) Tj ET Q\n")
        });
        lines.collect()
    };
    let was = tagged("a clip a line", &clipped(&OWN));
    let text = "Every paragraph keeps a box of its own, and a text that is put in its place goes \
                no further than it.";
    let anew = [
        "Every paragraph keeps a box of",
        "its own, and a text that is put in",
        "its place goes no further than it.",
    ];
    let is = given("a clip a line", &was, say(text));
    assert_eq!(lines(&is), from_300(&anew));
    is_whole("a clip a line", &is);

    // There is none about a line below them.
    let page = read(&was.editor(), 0);
    let area = longer(&page.paragraphs()[0], 3.0);
    let more = format!("{} {MORE}", OWN.join(" "));
    let is = refused("a line more", &was, &[say(&more).in_area(area)]);
    assert!(matches!(is, EditError::CutByClip { .. }), "{is}");

    // Two clips one after the other that are the same are one.
    let same = OWN.iter().zip(0..).map(|(text, at)| {
        let y = 300 - 12 * at;
        format!("q 55 200 160 110 re W n BT /F0 10 Tf 60 {y} Td ({text}) Tj ET Q\n")
    });
    let was = tagged("the same clip", &same.collect::<String>());
    let is = given("the same clip", &was, say(&more).in_area(area));
    let all: Vec<&str> = OWN.into_iter().chain(MORE_LINES).collect();
    assert_eq!(lines(&is), from_300(&all));
    is_whole("the same clip", &is);
    let runs = |document: &Document| -> Vec<ObjectId> {
        let page = read(&document.editor(), 0);
        let lines = page.paragraphs()[0].lines.iter();
        let runs = lines.flat_map(|line| line.runs.iter().map(|run| run.object.clone()));
        runs.collect()
    };
    assert_eq!(runs(&is)[..3], runs(&was)[..]);
}
