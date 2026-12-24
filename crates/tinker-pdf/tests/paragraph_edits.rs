//! Paragraphs of a page given other texts (`docs/design/text-editing.md`): what that
//! changes of the page, and what stays where it was.

use tinker_pdf::page_objects::{
    edit_paragraphs, EditError, Edited, FaceWarning, ObjectKind, ParagraphEdit,
};
use tinker_pdf::{Alignment, Document, FontMetrics, FormXObject, Glyph, Tag, WriteOptions};

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use embed_support::{pdf, stream, Face};
use text_edit_support::{
    content, fonts, longer, over_boxes, pictures, read, reworded, reworded_if_it_fits, saved, seen,
    text, width, Shown, BELOW, BOLD, SANS,
};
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

/// The same, the spaces of each of `lines` that has an end as wide as take it there, by `Tw`.
#[track_caller]
fn filled(label: &str, lines: &[(&str, f64, Option<f64>)]) -> Document {
    let shown = lines.iter().zip(0..).map(|((text, x, end), at)| {
        let y = 300 - 12 * at;
        let left = end.map_or(0.0, |end| end - x - wide(text));
        let each = left / text.matches(' ').count().max(1) as f64;
        format!("BT /F0 10 Tf {each} Tw {x} {y} Td ({text}) Tj ET\n")
    });
    tagged(label, &shown.collect::<String>())
}

/// Each line of the one paragraph of `document` with from where to where it goes, to a
/// thousandth of a point; and how the paragraph is set.
#[track_caller]
fn reach(document: &Document) -> (Vec<Line>, Alignment) {
    let page = read(&document.editor(), 0);
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph and not {}", page.paragraphs().len());
    };
    let rounded = |at: f64| (at * 1e3).round() / 1e3;
    let lines = paragraph.lines.iter().map(|line| {
        let (from, _, to, _) = line.area.bounds();
        let text = line.text.trim_end().to_owned();
        (text, rounded(from), rounded(to))
    });
    (lines.collect(), paragraph.alignment)
}

/// What each line of page 0 of `document` is drawn by, where each is drawn by itself.
fn runs(document: &Document) -> Vec<String> {
    let content = content(document, 0);
    content.split("BT ").skip(1).map(str::to_owned).collect()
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

/// The lines of a justified paragraph from 60 to 210, the widest space of which is 4.65
/// points wider than one is by itself, and none of which is narrower.
const FILLED: [&str; 5] = [
    "A line that is before a word like",
    "incomprehensibility is stretched a",
    "good deal, and the ones that",
    "come after it less so, up to the",
    "last.",
];

/// Where a line that begins at 60 and says `text` ends by itself, to a thousandth of a point.
fn by_itself(text: &str) -> f64 {
    ((60.0 + wide(text)) * 1e3).round() / 1e3
}

/// A paragraph of `lines`, all of them but the last from 60 to `end`; and where each goes, as
/// [`reach`] has it.
#[track_caller]
fn justified(label: &str, end: f64, lines: &[&str]) -> (Document, Vec<Line>) {
    let last = lines.len() - 1;
    let ends = |at: usize| (at < last).then_some(end);
    let drawn = lines.iter().enumerate();
    let drawn: Vec<_> = drawn.map(|(at, line)| (*line, 60.0, ends(at))).collect();
    let document = filled(label, &drawn);
    let own = lines.iter().enumerate().map(|(at, line)| {
        let to = ends(at).unwrap_or(by_itself(line));
        ((*line).to_owned(), 60.0, to)
    });
    let own: Vec<Line> = own.collect();
    assert_eq!(reach(&document), (own.clone(), Alignment::Justify));
    (document, own)
}

/// **A line that is filled ends where it did as long as that has its spaces no wider than the
/// paragraph's are**: nothing after it is written then. Where they would be wider it holds
/// what more there is room for, and so does each after it.
#[test]
fn a_filled_line_ends_where_it_did_if_it_can() {
    let (was, own) = justified("a justified paragraph", 210.0, &FILLED);
    let text = FILLED.join(" ");
    let edited = |old: &str, new: &str| {
        assert!(text.contains(old));
        reworded(
            "a justified paragraph",
            &was,
            &[(0, &text.replace(old, new))],
        )
    };

    // Its spaces are 3.56 points wider now, and `last.` has room on it.
    let is = edited("the last.", "a last.");
    let mut set = own.clone();
    set[3].0 = "come after it less so, up to a".into();
    assert_eq!(reach(&is), (set, Alignment::Justify));
    let (before, after) = (runs(&was), runs(&is));
    for line in [0, 1, 2, 4] {
        assert_eq!(before[line], after[line], "{line}");
    }

    // They would be 6.77 wider, so that `last.` goes on it, which is the last then.
    let is = edited("less so, up to the", "less, the");
    let mut set = own[..3].to_vec();
    set.push(("come after it less, the last.".into(), 60.0, 176.16));
    assert_eq!(reach(&is), (set, Alignment::Justify));

    // What there is no room for goes to the next line, and no further than it has to.
    let is = edited("good deal", "really good deal");
    let mut set = own.clone();
    set[2].0 = "really good deal, and the ones".into();
    set[3].0 = "that come after it less so, up to".into();
    set[4] = ("the last.".into(), 60.0, 95.02);
    assert_eq!(reach(&is), (set, Alignment::Justify));
    assert_eq!(runs(&is)[0], before[0]);
}

/// A line is set as tight as the paragraph has one that is, and no tighter, where that lets
/// what follows be or has its spaces nearer to what they are by themselves.
#[test]
fn a_filled_line_is_as_tight_as_others_are() {
    // The spaces of the second are narrower by 0.57 points, and of the fourth by 0.33.
    let own = [
        "Of the lines of this paragraph one",
        "is set tighter than the rest, and that",
        "is how much a line of it may be",
        "drawn in at the most, when a word",
        "is a little longer.",
    ];
    let (was, lines) = justified("a justified paragraph", 210.0, &own);
    let text = own.join(" ");

    // By 0.41 now.
    let is = text.replace("a line of", "each line of");
    let is = reworded("a justified paragraph", &was, &[(0, &is)]);
    let mut set = lines.clone();
    set[2].0 = "is how much each line of it may be".into();
    assert_eq!(reach(&is), (set, Alignment::Justify));
    for line in [0, 1, 3, 4] {
        assert_eq!(runs(&is)[line], runs(&was)[line], "{line}");
    }

    // The third line is tighter by 0.33 and would be wider by 4.15 without its last word;
    // the fourth is wider by 0.63 and would be tighter by 0.5 with one more, which is
    // further from what a space is, one being drawn in by less than it is stretched.
    let other = [
        "Quite other words stand here",
        "now, and each line is set with",
        "spaces as near as can be to those",
        "the font has, with a word more or",
        "a word less, as it is.",
    ];
    let is = reworded("a justified paragraph", &was, &[(0, &other.join(" "))]);
    let (set, _) = reach(&is);
    for (line, text) in set.iter().zip(other) {
        assert_eq!(line.0, text);
    }
    assert!(set[..4]
        .iter()
        .all(|line| (line.1, line.2) == (60.0, 210.0)));
    assert_eq!(set[4].2, by_itself(other[4]));
}

/// A line that ends by itself in a justified paragraph has the spaces it has by itself, the
/// others around it filled still; and the last line is filled where the paragraph's was.
#[test]
fn a_line_that_ends_by_itself_is_not_filled() {
    let (was, own) = justified("a justified paragraph", 210.0, &FILLED);
    let text = FILLED.join(" ");
    let fed = text.replace("stretched a good", "stretched a\ngood");
    let is = reworded("a line feed", &was, &[(0, &fed)]);
    let mut set = own.clone();
    set[1].2 = by_itself(FILLED[1]);
    assert_eq!(reach(&is), (set.clone(), Alignment::Justify));
    // And so it does when another line is changed after it.
    let again = text.replace("the last.", "a last.");
    let is = reworded("changed again", &is, &[(0, &again)]);
    set[3].0 = "come after it less so, up to a".into();
    assert_eq!(reach(&is), (set, Alignment::Justify));

    // What ends the paragraph now is not filled any more.
    let is = reworded(
        "a shorter one",
        &was,
        &[(0, &text[..text.find(" good").unwrap()])],
    );
    let mut set = own[..2].to_vec();
    set[1].2 = by_itself(FILLED[1]);
    assert_eq!(reach(&is).0, set);

    let mut lines = FILLED.map(|line| (line, 60.0, Some(210.0)));
    lines[4].0 = "last one of them.";
    let was = filled("all lines filled", &lines);
    let text = lines.map(|(line, ..)| line).join(" ");
    let is = text.replace("last one", "very last one");
    let is = reworded("all lines filled", &was, &[(0, &is)]);
    let mut set = own.clone();
    set[4] = ("very last one of them.".into(), 60.0, 210.0);
    assert_eq!(reach(&is), (set, Alignment::Justify));
}

/// Text with no spaces between its words is filled by what stands between its ideographs,
/// and where a word of another script stands among them on either side of it.
#[test]
fn ideographs_are_spread_to_fill_a_line() {
    let own: String = ('\u{4E00}'..).take(40).collect();
    let face = Face::covering("Ideographs", &format!("{own}PDF"), 1000);
    let mut builder = text_edit_support::builder();
    assert!(builder.add_cid_font(b"C1", b"Ideographs", &face.truetype()));
    // Twelve of 10 points each are 5 short of 125.
    let chars: Vec<char> = own.chars().collect();
    let lines: Vec<String> = chars[..28]
        .chunks(12)
        .map(|line| line.iter().collect())
        .collect();
    let whole = lines.concat();
    builder.add_page(400.0, 400.0, |page| {
        page.tagged(b"P", |page| {
            for (line, y) in lines.iter().zip([300.0, 285.0, 270.0]) {
                let each = if line.chars().count() == 12 {
                    5.0 / 11.0
                } else {
                    0.0
                };
                // Each by itself, since what spaces the letters of a run spaces those it
                // is given.
                for (place, (at, c)) in line.char_indices().enumerate() {
                    let glyph = Glyph {
                        id: face.glyph_of(c).expect("a glyph for it"),
                        text: &line[at..at + c.len_utf8()],
                    };
                    let x = 60.0 + place as f64 * (10.0 + each);
                    assert!(page.glyphs(b"C1", 10.0, x, y, &[glyph]));
                }
            }
        });
    });
    let was = authored("lines of ideographs", builder.finish());
    assert_eq!(reach(&was).1, Alignment::Justify);

    let into: String = chars[28..31].iter().collect();
    let new = format!("{}{into}{}", &whole[..9], &whole[9..]);
    let latin = format!("{}PDF{}", &whole[..9], &whole[9..]);
    for (text, places) in [(&new, 11.0), (&latin, 9.0)] {
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let edit = ParagraphEdit::new(0, text).in_area(longer(&page.paragraphs()[0], BELOW));
        let edited = edit_paragraphs(&mut editor, &page, &[edit], &[]);
        edited.expect("the font has them, or gains them");
        let is = saved("lines of ideographs", &editor);
        assert_eq!(read(&is.editor(), 0).paragraphs()[0].text, *text);
        let glyphs = seen(&is, 0);
        let said: String = glyphs.iter().map(|glyph| &*glyph.text).collect();
        assert_eq!(said, *text);
        for (line, glyphs) in glyphs.chunks(12).enumerate() {
            let each = match line {
                0 => 5.0 / places,
                1 => 5.0 / 11.0,
                _ => 0.0,
            };
            let mut x = 60.0;
            let mut before: Option<&str> = None;
            for glyph in glyphs {
                let word = |text: &str| text.is_ascii();
                let apart = before.is_some_and(|before| !(word(before) && word(&glyph.text)));
                x += if apart { each } else { 0.0 };
                assert!(
                    (glyph.at.0 - x).abs() < 1e-3,
                    "{line}: {glyph:?}, not at {x}"
                );
                x += 10.0;
                before = Some(&glyph.text);
            }
        }
    }
}

/// What is filled of a line with a place in it that what comes after stands at, wherever what
/// is before it ends, is what comes after; and a line that ends in a hyphen is filled to that.
#[test]
fn a_line_is_filled_from_its_tab_on() {
    let after = "a value after it";
    let left = 90.0 - wide(after);
    let was = tagged(
        "a justified value",
        &format!(
            "BT /F1 10 Tf 60 300 Td (Name:) Tj /F0 10 Tf 60 0 Td {} Tw ({after}) Tj -60 -12 Td \
             {} Tw (that goes on to the line under) Tj 0 -12 Td 0 Tw (it.) Tj ET",
            left / 3.0,
            (150.0 - wide("that goes on to the line under")) / 6.0,
        ),
    );
    let own = format!("Name: {after} that goes on to the line under it.");
    assert_eq!(read(&was.editor(), 0).paragraphs()[0].text, own);
    assert_eq!(reach(&was).1, Alignment::Justify);
    let is = reworded(
        "a justified value",
        &was,
        &[(0, &own.replace("a value", "one value"))],
    );
    let (set, alignment) = reach(&is);
    let ends: Vec<(f64, f64)> = set.iter().map(|line| (line.1, line.2)).collect();
    let last = by_itself("it.");
    assert_eq!(ends[..2], [(60.0, 210.0), (60.0, 210.0)]);
    assert_eq!(
        (ends.last().unwrap().1, alignment),
        (last, Alignment::Justify)
    );
    let glyphs = seen(&is, 0);
    let bold = glyphs.iter().filter(|glyph| glyph.font == b"F1");
    let bold: Vec<f64> = bold.map(|glyph| glyph.at.0).collect();
    let value = glyphs
        .iter()
        .find(|glyph| glyph.font == b"F0")
        .expect("the value");
    assert_eq!((bold[0], value.at.0), (60.0, 120.0));

    let (was, _) = justified(
        "a word in two",
        195.0,
        &[
            "A line that ends in a hyphen-",
            "ated word, and goes on over",
            "another line.",
        ],
    );
    let text = "A line that ends in a unex\u{AD}pected word, and goes on over another line.";
    let is = reworded("a word in two", &was, &[(0, text)]);
    let (set, _) = reach(&is);
    assert_eq!(
        set[0],
        ("A line that ends in a unex\u{AD}".into(), 60.0, 195.0)
    );
    assert_eq!(set[1], ("pected word, and goes on".into(), 60.0, 195.0));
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

/// A page of `paragraphs`, each of lines 12 points apart in a `P` of its own, the first line
/// of one 60 points below the first of another.
#[track_caller]
fn page_of_lines(paragraphs: &[&[&str]]) -> Document {
    let mut builder = text_edit_support::builder();
    builder.add_page(400.0, 400.0, |page| {
        for (lines, at) in paragraphs.iter().zip(0..) {
            page.tagged(b"P", |page| {
                for (line, below) in lines.iter().zip(0..) {
                    let y = 300 - 60 * at - 12 * below;
                    page.raw(format!("BT /F0 10 Tf 60 {y} Td ({line}) Tj ET\n").as_bytes());
                }
            });
        }
    });
    authored("paragraphs one under another", builder.finish())
}

/// **A paragraph is named by a text it holds** where no other of the page holds it, as it
/// reads: whatever white space stands between its words, on one line or on two, and with a
/// word that is parted at the end of a line in one piece or as it is drawn. One that
/// none holds, or that more than one does, names nothing, and is refused with those that do.
#[test]
fn a_paragraph_is_named_by_a_text_it_holds() {
    let was = page_of_lines(&[
        &[
            "The first of them has a word that is par-",
            "ted at the end of a line.",
        ],
        &["In all 42 lines"],
        &["In all 420 lines"],
        &["The last"],
    ]);
    let page = read(&was.editor(), 0);
    let parted = "that is par\u{AD}ted at the end";
    assert!(page.paragraphs()[0].text.contains(parted));
    let by = |edit: ParagraphEdit| {
        let mut editor = was.editor();
        let edited = edit_paragraphs(&mut editor, &page, &[edit], &[]);
        edited.map(|edited| (edited, editor.save(&WriteOptions::default())))
    };
    for (at, held) in [
        (0, "The first of them"),
        (0, "a word that is parted at"),
        (0, "word  that\u{A0}is\npar-\nted at the"),
        (0, parted),
        (1, "42 lines"),
        (2, "420"),
        (2, "all 420 lines"),
        (3, "The last"),
    ] {
        let is = by(ParagraphEdit::holding(held, "Another")).expect("one holds it");
        let expected = by(ParagraphEdit::new(at, "Another")).expect("there is one");
        assert!(is == expected, "{held}");
    }
    for (held, paragraphs) in [
        ("In all 42", vec![1, 2]),
        ("st", vec![0, 3]),
        ("In all 43", vec![]),
        ("in all 42", vec![]),
        ("lines In all", vec![]),
        ("", vec![0, 1, 2, 3]),
    ] {
        let refused = by(ParagraphEdit::holding(held, "Another")).expect_err("not one");
        let said = match paragraphs.len() {
            0 => format!("no paragraph of the page holds {held:?}"),
            count => format!("{count} paragraphs of the page hold {held:?}"),
        };
        assert_eq!(refused.to_string(), said);
        let holding = held.to_owned();
        assert_eq!(
            refused,
            EditError::NotOneParagraph {
                holding,
                paragraphs
            }
        );
    }
}

/// The exit criterion of ED-02.14: **every way a paragraph is edited is reached by its
/// place and by a text it holds alike**: one an element claims and one none does; a text
/// whose font gains a glyph for it out of the face it was cut from, one that is shown in
/// another face, and one that no face draws; and one there is no room for but in an area
/// that has some.
#[test]
fn every_path_is_reached_by_place_and_by_text() {
    let face = |face: &[u8]| FontMetrics::from_bytes(face.to_vec()).expect("the face reads");
    let serif = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    let own = [
        "Some words of a paragraph that",
        "goes on to a second line.",
    ];
    let page = "BT /F0 10 Tf 60 300 Td (Some words of a paragraph that) Tj 0 -12 Td \
                (goes on to a second line.) Tj 0 -48 Td (Another) Tj ET";
    let is_tagged = page_of_lines(&[&own, &["Another"]]);
    let is_not = authored("not tagged", text_edit_support::page_of(&[page]));
    let (longer_by, other) = (" And on to a third one.", " And on to a third \u{3A9}.");
    let told = |edited: &Edited| -> Vec<&'static str> {
        let warnings = edited.warnings.iter();
        let told = warnings.map(|warning| match warning {
            FaceWarning::Fallback { .. } => "fallback",
            FaceWarning::NotDrawn { .. } => "not drawn",
            _ => "another",
        });
        told.collect()
    };
    for (label, was) in [("tagged", &is_tagged), ("untagged", &is_not)] {
        let own = own.join(" ");
        let page = read(&was.editor(), 0);
        assert_eq!(page.paragraphs()[0].text, own, "{label}");
        assert_eq!(page.paragraphs()[0].element.is_some(), label == "tagged");
        let area = text_edit_support::longer(&page.paragraphs()[0], 1.0);
        let changed = own.replace("Some", "The");
        let greek = own.replace("Some", "\u{3A9}");
        let private = own.replace("Some", "\u{E001}");
        type Case<'c> = (&'c str, &'c str, Vec<FontMetrics>, bool, &'c [&'c str]);
        let cases: [Case<'_>; 5] = [
            ("changed", &changed, vec![], false, &[]),
            (
                "extended",
                &greek,
                vec![face(text_edit_support::WHOLE)],
                false,
                &[],
            ),
            ("fallback", &greek, vec![face(serif)], false, &["fallback"]),
            ("not drawn", &private, vec![], false, &["not drawn"]),
            ("longer", longer_by, vec![], true, &[]),
        ];
        for (kind, text, faces, is_longer, warnings) in cases {
            let label = format!("{label}, {kind}");
            let text = match is_longer {
                true => format!("{own}{text}"),
                false => text.to_owned(),
            };
            let edits = [
                ParagraphEdit::new(0, &*text),
                ParagraphEdit::holding("words of a", &*text),
            ];
            let made = edits.map(|edit| {
                let edit = if is_longer { edit.in_area(area) } else { edit };
                let mut editor = was.editor();
                let page = read(&editor, 0);
                let edited = edit_paragraphs(&mut editor, &page, &[edit], &faces);
                let edited = edited.unwrap_or_else(|refused| panic!("{label}: {refused}"));
                assert_eq!(told(&edited), warnings, "{label}");
                (
                    editor.save(&WriteOptions::default()),
                    saved(&label, &editor),
                )
            });
            let [(by_place, is), (by_text, _)] = made;
            assert!(by_place == by_text, "{label}");
            let page = read(&is.editor(), 0);
            assert_eq!(page.paragraphs()[0].text, text, "{label}");
            assert_eq!(page.paragraphs()[1].text, "Another", "{label}");
        }

        // There is no room for a third line without the area.
        let text = format!("{own}{other}");
        for edit in [
            ParagraphEdit::new(0, &*text),
            ParagraphEdit::holding("words of a", &*text),
        ] {
            let mut editor = was.editor();
            let page = read(&editor, 0);
            let refused = edit_paragraphs(&mut editor, &page, &[edit], &[face(serif)]);
            let Err(EditError::Overflow { paragraph, lines }) = refused else {
                panic!("{label}: {refused:?}");
            };
            assert_eq!((paragraph, lines.len()), (0, 1), "{label}: {lines:?}");
            assert!(!editor.is_dirty(), "{label}");
        }
    }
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

/// A word put in between two is set as the letters beside it, and not as the space it comes
/// after, whatever font that is shown in; and one that stands for another is set as that one
/// all over.
#[test]
fn what_is_put_after_a_space_is_set_as_letters_are() {
    let fonts = |shown: &str, text: &str| -> String {
        let shown = format!("BT /F0 10 Tf 60 300 Td {shown} ET");
        let was = tagged("two fonts", &shown);
        let is = reworded("two fonts", &was, &[(0, text)]);
        assert_eq!(read(&is.editor(), 0).paragraphs()[0].text, text);
        let glyphs = seen(&is, 0).into_iter();
        glyphs.map(|glyph| char::from(glyph.font[1])).collect()
    };
    let plain = "/F0 10 Tf";
    let bold = "/F1 10 Tf";
    // Every space in the font no letter is in.
    let shown = format!("(one) Tj {bold} ( ) Tj {plain} (two) Tj {bold} ( ) Tj {plain} (six) Tj");
    assert_eq!(fonts(&shown, "one and two or six"), "0".repeat(14));
    assert_eq!(fonts(&shown, "so one two six too"), "0".repeat(14));
    // Between two words in fonts of their own it is as the one the space is of.
    let before = format!("{bold} (one ) Tj {plain} (two) Tj");
    assert_eq!(fonts(&before, "one and two"), "111111000");
    assert_eq!(fonts(&before, "one untwo"), "11100000");
    let after = format!("{bold} (one) Tj {plain} ( two) Tj");
    assert_eq!(fonts(&after, "one and two"), "111000000");
    let neither = format!("(one) Tj {bold} ( ) Tj /C0 10 Tf <003A003A> Tj");
    assert!(fonts(&neither, "one and WW").starts_with("000000"));
}

/// Asserts that the first page of `is` shows what that of `set` does: each glyph in the font
/// and at the place it has there, and all of it drawn as it is.
#[track_caller]
fn is_shown_as(label: &str, is: &Document, set: &Document) {
    let (glyphs, expected) = (seen(is, 0), seen(set, 0));
    assert_eq!(glyphs.len(), expected.len(), "{label}");
    for (is, set) in glyphs.iter().zip(&expected) {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let is_there = near(is.at.0, set.at.0) && near(is.at.1, set.at.1);
        let is_alike = is.text == set.text && is.font == set.font;
        assert!(is_there && is_alike, "{label}: {is:?} is not {set:?}");
    }
    for (is, set) in pictures(is, 0).into_iter().zip(pictures(set, 0)) {
        render_support::same_picture(is, set, label);
    }
}

/// `was` with its one paragraph saying `text`, with `faces` at hand; and what is told of it.
#[track_caller]
fn given(was: &Document, text: &str, faces: &[FontMetrics]) -> (Document, Vec<FaceWarning>) {
    let mut editor = was.editor();
    let page = read(&editor, 0);
    let edits = [ParagraphEdit::new(0, text)];
    let edited = edit_paragraphs(&mut editor, &page, &edits, faces).expect("it is edited");
    let is = saved(text, &editor);
    assert_eq!(read(&is.editor(), 0).paragraphs()[0].text, text);
    (is, edited.warnings)
}

/// The one face at hand, which is called `name` and has the characters `has`.
fn at_hand(name: &'static str, has: &str) -> Vec<FontMetrics> {
    let face = Face::covering(name, has, 500).truetype();
    vec![FontMetrics::from_bytes(face).expect("the face reads")]
}

/// A face of a few capital letters.
fn capitals() -> Vec<FontMetrics> {
    at_hand("Capitals", "DEHIMN")
}

/// **What the font of a word does not show another font of its paragraph does**, as large as
/// the word and in its colour, and each letter its own font has is in that still. No face is
/// asked for it, and nothing is told.
#[test]
fn a_word_is_shown_in_another_font_of_its_paragraph() {
    let page = |word: &str| {
        let shown = format!(
            "BT /F0 10 Tf 60 300 Td (One of these ) Tj 1 0 0 rg /F2 8 Tf {word} 0 g \
             /F0 10 Tf ( words is to be another) Tj ET"
        );
        tagged("a word of small letters", &shown)
    };
    let was = page("(small) Tj");
    // A space is as wide as those of the paragraph are: 0.278 of an em of 10 points.
    let parted = "(in) Tj /F0 8 Tf ( ) Tj /F2 8 Tf [-69.5 (me)] TJ";
    for (word, shown) in [
        ("HIDE", "/F0 8 Tf (HIDE) Tj"),
        ("mINe", "(m) Tj /F0 8 Tf (IN) Tj /F2 8 Tf (e) Tj"),
        ("in me", parted),
    ] {
        let text = format!("One of these {word} words is to be another");
        let (is, told) = given(&was, &text, &capitals());
        assert_eq!(told, [], "{word}");
        is_shown_as(word, &is, &page(shown));
    }
}

/// The face this build carries that is asked first for a word no font at hand shows.
fn carried() -> Option<&'static str> {
    if cfg!(feature = "bundled-fonts") {
        Some("LiberationSans")
    } else if cfg!(feature = "fallback-scripts") {
        Some("NotoSans-Regular")
    } else {
        None
    }
}

/// **One that is heavier or slanted otherwise is asked after every face at hand**, and before
/// a character is left to its name.
#[test]
fn a_font_of_another_weight_is_asked_after_every_face() {
    let page = |word: &str, last: &str| {
        let shown = format!(
            "BT /F1 10 Tf 60 300 Td (One of these ) Tj /F2 8 Tf {word} Tj /F1 10 Tf \
             ( words is to be ) Tj {last} 10 Tf (another) Tj ET"
        );
        tagged("a word between bold ones", &shown)
    };
    for (last, faces, lends) in [
        ("/F1", Vec::new(), carried()),
        ("/F1", capitals(), Some("Capitals")),
        // There is one as heavy further on.
        ("/F0", capitals(), None),
    ] {
        let text = "One of these HIDE words is to be another";
        let (is, told) = given(&page("(small)", last), text, &faces);
        let Some(face) = lends else {
            assert_eq!(told, []);
            is_shown_as(last, &is, &page(&format!("{last} 8 Tf (HIDE)"), last));
            continue;
        };
        let [FaceWarning::Fallback { text, face: by, .. }] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!((&**text, &**by), ("HIDE", face));
    }
}

/// A Type 3 font (9.6.5) of the letters from `first` to `last`, each a box as wide as Liberation
/// Sans has it, `unit` ems to one of its hundred units.
fn of_procedures(first: char, last: char, unit: f64) -> String {
    let all = |of: &dyn Fn(char) -> String| (first..=last).map(of).collect::<String>();
    let (from, to) = (u32::from(first), u32::from(last));
    format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] \
         /FontMatrix [{unit} 0 0 {unit} 0 0] /CharProcs << {} >> \
         /Encoding << /Type /Encoding /Differences [{from} {}] >> \
         /FirstChar {from} /LastChar {to} /Widths [{}] /Resources << >> >>",
        all(&|c| format!("/{c} 7 0 R ")),
        all(&|c| format!("/{c} ")),
        all(&|c| format!("{:.3} ", width(&SANS, c) * 100.0)),
    )
}

/// A page whose one paragraph shows `shown` from 60, 300 on in the two fonts `fonts` spell:
/// `/T0` and `/T1`, or in place of that `/G1`, a graphics state that has it at a size of 1. The
/// procedure of each letter of either is object 7.
#[track_caller]
fn in_fonts(label: &str, fonts: [String; 2], shown: &str) -> Document {
    let content = format!("/P << /MCID 0 >> BDC BT 1 0 0 1 60 300 Tm {shown} ET EMC");
    let resources = match shown.contains("/G1") {
        true => "/Font << /T0 5 0 R >> /ExtGState << /G1 << /Font [6 0 R 1] >> >>",
        false => "/Font << /T0 5 0 R /T1 6 0 R >>",
    };
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Contents 4 0 R \
         /StructParents 0 /Resources << {resources} >> >>"
    );
    let [first, second] = fonts.map(String::into_bytes);
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 8 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        page.into_bytes(),
        stream("", content.as_bytes()),
        first,
        second,
        stream("", b"500 0 d0 0 0 40 70 re f"),
        b"<< /Type /StructTreeRoot /K 9 0 R /ParentTree << /Nums [0 [9 0 R]] >> >>".to_vec(),
        b"<< /Type /StructElem /S /P /P 8 0 R /Pg 3 0 R /K 0 >>".to_vec(),
    ];
    authored(label, pdf(&objects))
}

/// **It is as large there as the word's own letters are**, whatever size either font is drawn
/// at, and what comes after it stands where it ends: in fonts of procedures (9.6.5) one of
/// which has letters ten times as high as the other at the same size. The page has a name for
/// it then, though a graphics state alone selected it (8.4.5).
#[test]
fn another_font_shows_a_word_as_large_as_its_own() {
    let wide = |text: &str| text.chars().map(|c| width(&SANS, c) * 10.0).sum::<f64>();
    let (second, third) = (63.0 + wide("some"), 66.0 + wide("somewords"));
    for selects in ["/T1 1 Tf", "/G1 gs"] {
        let shown = format!(
            "/T0 10 Tf (some) Tj 1 0 0 1 {second} 300 Tm (words) Tj \
             1 0 0 1 {third} 300 Tm {selects} (LETTERS) Tj"
        );
        let own = [of_procedures('a', 'z', 0.01), of_procedures('A', 'Z', 0.1)];
        let was = in_fonts("two fonts of procedures", own, &shown);
        let (is, told) = given(&was, "LED me LETTERS", &[]);
        assert_eq!(told, [], "{selects}");
        assert_eq!(fonts(&is.editor(), 0).len(), 2, "{selects}");
        let mut glyphs = seen(&is, 0);
        glyphs.sort_by(|a, b| a.at.0.total_cmp(&b.at.0));
        let mut glyphs = glyphs.into_iter();
        let mut at = 60.0;
        for word in ["LED", "me", "LETTERS"] {
            for c in word.chars().map(String::from) {
                let glyph = glyphs.next().expect("each letter is shown");
                let to = at + wide(&c);
                let off = (glyph.at.0 - at).abs().max((glyph.to.0 - to).abs());
                let is_small = glyph.font == b"T0";
                let is_own = glyph.text == c && is_small == (word == "me");
                assert!(off < 1e-2 && is_own, "{selects}: {c} at {at} is {glyph:?}");
                at = to;
            }
            at += 3.0;
        }
        assert!(glyphs.next().is_none(), "{selects}");
    }
}

/// **A font of symbols that does not say what its codes stand for is asked for no letter**
/// (9.10.2), though a reader takes the code of a bullet for one.
#[test]
fn a_font_of_symbols_is_asked_for_no_letter() {
    let symbols = "<< /Type /Font /Subtype /TrueType /BaseFont /Bullets /FirstChar 108 \
         /LastChar 108 /Widths [600] /FontDescriptor << /Type /FontDescriptor \
         /FontName /Bullets /Flags 4 /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 \
         /Descent -200 /CapHeight 700 /StemV 80 >> >>";
    let fonts = [of_procedures('a', 'z', 0.01), symbols.to_owned()];
    let shown = "/T1 10 Tf (l) Tj 1 0 0 1 75 300 Tm /T0 10 Tf (small) Tj";
    let was = in_fonts("a bullet", fonts, shown);
    let (is, told) = given(&was, "l HIDE", &capitals());
    assert!(
        matches!(&told[..], [FaceWarning::Fallback { .. }]),
        "{told:?}"
    );
    let glyphs = seen(&is, 0).into_iter();
    let bullets: Vec<Shown> = glyphs.filter(|glyph| glyph.font == b"T1").collect();
    assert_eq!(bullets.len(), 1, "{bullets:?}");
}

/// The hyphen a line ends in is another font's where the word's own has none, as a letter
/// would be: of one as heavy before a face at hand is asked, and of one that is not after.
#[test]
fn a_hyphen_is_shown_in_another_font() {
    for (other, faces, lends) in [
        ("F0", at_hand("Hyphen", "-"), None),
        ("F1", Vec::new(), carried()),
        ("F1", at_hand("Hyphen", "-"), Some("Hyphen")),
    ] {
        let face = Face::covering("Plain", "abcdefghijklmnopqrstuvwxyz ", 500);
        let mut builder = text_edit_support::builder();
        assert!(builder.add_embedded_font(b"F4", b"Plain", &face.truetype()));
        let shown = format!(
            "BT /F4 10 Tf 60 300 Td (some words that go on to the end) Tj \
             0 -12 Td (of it here ) Tj /{other} 10 Tf (Sans) Tj ET"
        );
        builder.add_page(400.0, 400.0, |page| {
            page.tagged(b"P", |page| page.raw(shown.as_bytes()));
        });
        let was = authored("a font of no hyphen", builder.finish());
        let text = "some words that go on to fore\u{AD}cast of it here Sans";
        let (is, told) = given(&was, text, &faces);
        let glyphs = seen(&is, 0).into_iter();
        let others: Vec<Shown> = glyphs.filter(|glyph| glyph.font != b"F4").collect();
        let says: String = others.iter().map(|glyph| &*glyph.text).collect();
        assert_eq!(says, "-Sans", "{other}");
        // After the 29 characters before it, each half an em wide.
        let off = (others[0].at.0 - 205.0).abs();
        assert!(off < 1e-3, "{other}: {:?}", others[0]);
        match (lends, &told[..]) {
            (None, []) => assert_eq!(others[0].font, other.as_bytes()),
            (Some(lends), [FaceWarning::Fallback { text, face, .. }]) => {
                assert_eq!((&**text, &**face), ("\u{AD}", lends));
            }
            _ => panic!("{other}: {lends:?} is told as {told:?}"),
        }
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

    // What both say is a name of neither.
    let mut editor = is.editor();
    let page = read(&editor, 0);
    let edits = [ParagraphEdit::holding("another", "A third.")];
    edit_paragraphs(&mut editor, &page, &edits, &[]).expect("one holds it");
    assert_eq!(
        says(&saved("the second alone", &editor)),
        ["One.", "A third."]
    );
    let mut editor = was.editor();
    let page = read(&editor, 0);
    let edits = [ParagraphEdit::holding("a text of its own", "A third.")];
    let refused = edit_paragraphs(&mut editor, &page, &edits, &[]);
    let holding = "a text of its own".to_owned();
    let paragraphs = vec![0, 1];
    let expected = EditError::NotOneParagraph {
        holding,
        paragraphs,
    };
    assert_eq!(refused, Err(expected));
}

/// Numbers that follow from each other as if by chance.
struct Chance(u64);

/// `text` as a string of a content stream has it.
fn escaped(text: &str) -> String {
    text.replace('(', "\\(").replace(')', "\\)")
}

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % end
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// `text` with a few of its words gone, others put between them and in their place.
    fn changed(&mut self, text: &str) -> String {
        let mut new: Vec<&str> = text.split(' ').collect();
        for _ in 0..1 + self.below(4) {
            let at = self.below(new.len().max(1));
            match self.below(3) {
                0 if new.len() > 1 => drop(new.remove(at)),
                1 => new.insert(at, self.one(&WORDS)),
                _ => new[at] = self.one(&WORDS),
            }
        }
        new.join(" ")
    }

    /// Operators that show `line`, a line of 10 points, in one of the ways there are: no
    /// wider than `measure`, where one is given, and where it is filled as wide as that, by
    /// its spaces.
    fn shown(&mut self, line: &str, measure: Option<f64>, is_filled: bool) -> String {
        let spaces = line.matches(' ').count();
        let filled = measure.filter(|_| is_filled && spaces > 0);
        let each = |own: f64| filled.map_or(0.0, |measure| (measure - own) / spaces as f64);
        let (shown, own) = match self.below(4) {
            0 => (format!("({}) Tj", escaped(line)), wide(line)),
            // Word by word, in one face or the other, the wider where there is room for it.
            1 => {
                let mut own = wide(line);
                let words = line.split_inclusive(' ').map(|word| {
                    let of = |face| word.chars().map(|c| width(face, c) * 10.0).sum::<f64>();
                    let bold = own + of(&BOLD) - of(&SANS);
                    let fits = measure.is_none_or(|measure| bold <= measure);
                    let font = match self.below(2) {
                        1 if fits => "F1",
                        _ => "F0",
                    };
                    if font == "F1" {
                        own = bold;
                    }
                    format!("/{font} 10 Tf ({}) Tj ", escaped(word))
                });
                (words.collect(), own)
            }
            // A letter at a time, each moved a little.
            2 => {
                let (mut own, mut last) = (wide(line), 0);
                let letters = line.chars().map(|c| {
                    own -= f64::from(last) / 100.0;
                    last = self.one(&[0, 20, -15]);
                    format!("({}) {last} ", escaped(&c.to_string()))
                });
                (format!("[{}] TJ", letters.collect::<String>()), own)
            }
            // No spaces, but as far apart as they are wide.
            _ => {
                let words = line.split(' ').map(|word| format!("({})", escaped(word)));
                let by = -278.0 - 100.0 * each(wide(line));
                let shown = words.collect::<Vec<_>>().join(&format!(" {by} "));
                return format!("[{shown}] TJ");
            }
        };
        match filled {
            Some(_) => format!("{} Tw {shown}", each(own)),
            None => shown,
        }
    }
}

/// What the first page of `document` shows, in the order it is drawn in: the text of its runs,
/// and a `|` for every path.
fn in_order(document: &Document) -> String {
    let page = read(&document.editor(), 0);
    let objects = page.walk().into_iter();
    let objects = objects.map(|(_, object)| match &object.kind {
        ObjectKind::Text(run) => run.text.clone(),
        _ => "|".to_owned(),
    });
    objects.collect()
}

/// Holds all that is shown on one of the boxes painted on the first page of `document` to be
/// drawn over it.
#[track_caller]
fn is_seen(label: &str, document: &Document) {
    let on = over_boxes(document);
    let hidden: Vec<_> = on.iter().filter(|(_, _, is_over)| !is_over).collect();
    assert!(hidden.is_empty(), "{label}: {hidden:?}");
}

/// **A word that goes onto a box is drawn over it**, by a run that is drawn after that and
/// stands in the same sequence as its own, or in another that the same element claims; and it
/// has the colour it had.
#[test]
fn a_word_goes_over_the_box_it_goes_onto() {
    let before = "One of the words is ";
    let (x, on) = (60.0 + wide(before), wide("marked"));
    let end = x + on;
    let shown = [
        format!("BT 0 g /F0 10 Tf 60 300 Td ({before}) Tj ET\n"),
        format!("BT 1 0 0 rg /F0 10 Tf {x} 300 Td (marked) Tj ET\n"),
        format!("BT 0 g /F0 10 Tf {end} 300 Td ( in yellow.) Tj ET\n"),
    ];
    let painted = format!("1 1 0 rg {x} 297 {on} 12 re f\n");
    let [first, marked, after] = &shown;
    let one = tagged("one", &format!("{first}{painted}{marked}{after}"));
    let mut builder = text_edit_support::builder();
    builder.add_page(400.0, 400.0, |page| {
        for (at, shown) in shown.iter().enumerate() {
            if at == 1 {
                page.raw(format!("/Artifact BMC {painted}EMC").as_bytes());
            }
            let tag = Tag::new(b"P").keyed(1, at as u64);
            page.tagged_with(&tag, |page| page.raw(shown.as_bytes()));
        }
    });
    let several = authored("several", builder.finish());

    for (label, was) in [("one", one), ("several", several)] {
        let is = "One of quite a few words is marked in yellow.";
        let edited = reworded(label, &was, &[(0, is)]);
        is_seen(label, &edited);
        assert_eq!(
            in_order(&edited),
            "One of quite a few |words is marked in yellow.",
            "{label}"
        );
        let lines = text(&edited, 0);
        let lines: Vec<&str> = lines.lines().map(str::trim_end).collect();
        assert_eq!(lines.join(" "), is, "{label}");
        let page = read(&edited.editor(), 0);
        let mut red = String::new();
        for (_, object) in page.walk() {
            if let ObjectKind::Text(run) = &object.kind {
                if object.fill.light == [255, 0, 0] {
                    red += &run.text;
                }
            }
        }
        assert_eq!(red, "marked", "{label}");
        let [paragraph] = page.paragraphs() else {
            panic!("{label}: one paragraph");
        };
        assert_eq!(paragraph.text, is, "{label}");
        assert!(paragraph.element.is_some(), "{label}");
    }
}

/// **What follows a word that waits for a box waits for the word**: a line that stays as it was
/// is drawn after the one before it still.
#[test]
fn what_follows_a_word_is_drawn_after_it() {
    let (first, on) = ("Some of the words", 60.0 + wide("Some of the words "));
    let (second, last) = ("highlighted in yellow ", "and so on.");
    let shown = format!(
        "BT /F0 10 Tf 60 300 Td ({first}) Tj 0 -12 Td ({second}) Tj ET \
         q .9 g {on} 297 40 12 re f Q \
         BT /F0 10 Tf {} 288 Td ({last}) Tj ET",
        60.0 + wide(second)
    );
    let was = tagged("lines", &shown);
    let is = format!("{first} here {second}{last}");
    let edited = reworded("lines", &was, &[(0, &is)]);
    is_seen("lines", &edited);
    assert_eq!(
        in_order(&edited),
        format!("{first} |here {second}{last}"),
        "the box is painted before the last run"
    );
    let lines = text(&edited, 0);
    let lines: Vec<&str> = lines.lines().map(str::trim_end).collect();
    assert_eq!(lines, [format!("{first} here"), format!("{second}{last}")]);
}

/// **A word is shown by its own run where nothing painted there hides it**: beside a box, and
/// on a line that is under it, which covers of a letter as good as nothing.
#[test]
fn a_word_stays_with_its_run_where_it_is_seen() {
    let (x, on) = (60.0 + wide("One is "), wide("marked"));
    for (tall, is, order) in [
        (
            12.0,
            "One marked in it, so far.",
            "One |marked in it, so far.",
        ),
        (0.6, "One is i marked in it.", "One is i |marked in it."),
    ] {
        let shown = format!(
            "BT /F0 10 Tf 60 300 Td (One is ) Tj ET {x} 298.4 {on} {tall} re f \
             BT 1 g /F0 10 Tf {x} 300 Td (marked in it.) Tj ET"
        );
        let was = tagged(is, &shown);
        let edited = reworded(is, &was, &[(0, is)]);
        assert_eq!(in_order(&edited), order);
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

/// **Whatever a paragraph is given to say, no word of it is hidden by what is painted there**,
/// and it is extracted as that: words in runs of their own, some of them on a box painted
/// before them, in one sequence or in one for each.
#[test]
fn any_change_is_seen_over_what_is_painted() {
    let (mut made, mut refused) = (0, 0);
    for seed in 0..64 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let count = 3 + chance.below(30);
        let words: Vec<&str> = (0..count).map(|_| chance.one(&WORDS)).collect();
        let is_apart = chance.below(2) == 0;
        let mut runs: Vec<(String, String)> = Vec::new();
        let broken = broken(&words, 140.0);
        for (at, line) in broken.iter().enumerate() {
            let (mut x, y) = (60.0, 380.0 - 12.0 * at as f64);
            for word in line.split_inclusive(' ') {
                let on = match chance.below(3) {
                    0 => format!(".9 g {x} {} {} 12 re f", y - 3.0, wide(word.trim_end())),
                    _ => String::new(),
                };
                let (light, shown) = (chance.one(&["0", ".4"]), escaped(word));
                let shown = format!("BT {light} g /F0 10 Tf {x} {y} Td ({shown}) Tj ET");
                runs.push((on, shown));
                x += wide(word);
            }
        }
        let mut builder = text_edit_support::builder();
        builder.add_page(400.0, 400.0, |page| match is_apart {
            true => {
                for ((on, shown), order) in runs.iter().zip(0..) {
                    page.raw(on.as_bytes());
                    let tag = Tag::new(b"P").keyed(1, order);
                    page.tagged_with(&tag, |page| page.raw(shown.as_bytes()));
                }
            }
            false => page.tagged(b"P", |page| {
                for (on, shown) in &runs {
                    page.raw(format!("{on}\n{shown}").as_bytes());
                }
            }),
        });
        let label = format!("{seed}: {broken:?}, apart: {is_apart}");
        let was = authored(&label, builder.finish());
        let page = read(&was.editor(), 0);
        let new = chance.changed(&page.paragraphs()[0].text);
        let label = format!("{label}, given {new:?}");
        let Some(edited) = reworded_if_it_fits(&label, &was, &[(0, &new)]) else {
            refused += 1;
            continue;
        };
        made += 1;
        is_seen(&label, &edited);
        // Lines, and the parts of a word a line ends in, without what parts them.
        let plain = |text: &str| text.replace([' ', '\n', '-', '\u{AD}'], "");
        assert_eq!(plain(&text(&edited, 0)), plain(&new), "{label}");
    }
    assert!(made > 4 * refused, "{made} made and {refused} refused");
}

/// **Whatever a paragraph says and however it is shown, what is changed of it reads back**,
/// and its lines stay in its box, which those of a justified one fill: texts of any words, on
/// the left, the right, in the middle or from side to side, words of which come, go and
/// change.
#[test]
fn any_change_reads_back() {
    let (mut made, mut refused) = (0, 0);
    for seed in 0..64 {
        let mut chance = Chance(seed * 0x9E37_79B9);
        let count = 3 + chance.below(40);
        let words: Vec<&str> = (0..count).map(|_| chance.one(&WORDS)).collect();
        let measure = chance.one(&[90.0, 140.0, 200.0]);
        // Where its lines stand, if they are not to fill the box.
        let align = chance.one(&[Some(0.0), Some(0.5), Some(1.0), None, None]);
        let mut shown = String::new();
        let broken = broken(&words, measure);
        for (at, line) in broken.iter().enumerate() {
            let x = 60.0 + align.unwrap_or_default() * (measure - wide(line));
            let y = 380.0 - 12.0 * at as f64;
            let own = align.is_none().then_some(measure);
            let line = chance.shown(line, own, at + 1 < broken.len());
            shown += &format!("BT /F0 10 Tf 0 Tw {x} {y} Td {line} ET\n");
        }
        let was = tagged("words by chance", &shown);
        let page = read(&was.editor(), 0);
        let [paragraph] = page.paragraphs() else {
            panic!("{seed}: one paragraph");
        };
        let new = chance.changed(&paragraph.text);
        let Some(is) = reworded_if_it_fits(&format!("{seed}"), &was, &[(0, &new)]) else {
            refused += 1;
            continue;
        };
        made += 1;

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
            // A word alone may go out of it by as much as nobody sees.
            let is_word = !line.text.trim().contains(' ');
            let give = if is_word { 0.101 } else { 1e-3 };
            let inside = from > x0 - give && to < x1 + give;
            assert!(inside, "{seed}: {line:?}, outside of {x0} to {x1}");
        }
        // By chance others may look as if they were.
        let justified = align.is_none() && paragraph.alignment == Alignment::Justify;
        let filled = edited.lines.iter().rev().skip(1).filter(|_| justified);
        for line in filled.filter(|line| line.text.trim().contains(' ')) {
            let (from, _, to, _) = line.area.bounds();
            let is_full = (from - x0).abs() < 1e-3 && (to - x1).abs() < 1e-3;
            assert!(is_full, "{seed}: {line:?}, not from {x0} to {x1}");
        }
    }
    assert!(made > 4 * refused, "{made} made and {refused} refused");
}
