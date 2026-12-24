//! Paragraphs whose text goes down columns, read and edited
//! (`docs/design/text-editing.md`, "The directions").

use std::sync::LazyLock;

use tinker_pdf::page_objects::{
    apply_with_faces, edit_paragraphs, replace_placeholders, Edit, Edited, FaceWarning,
    PageObjects, ParagraphEdit, Placeholder,
};
use tinker_pdf::{Alignment, Document, DocumentBuilder, FontMetrics, Glyph, PageBuilder};
use tinker_pdf_font::Sfnt;

mod content_grammar_support;
mod embed_support;
mod render_support;
mod text_edit_support;
mod written_support;
use embed_support::{sfnt, Face};
use text_edit_support::{
    down, draws_as, fonts, longer, over_boxes, read, saved, shown, text, Shown, BELOW,
};
use written_support::authored;

/// A text of kana and ideographs, with the marks that go between them.
const TALE: &str = "むかしむかし、あるところに、おじいさんとおばあさんがいました。\
    おじいさんは山へしばかりに、おばあさんは川へせんたくに行きました。";

/// What there is to change its characters for, beside every kana of its kind.
const OTHERS: &str = "「」ーカタナマチ大小町村家犬木水行年AB12";

/// The characters that have another glyph down a column, and which characters those glyphs
/// are the ones of along a line.
const FORMS: [(char, char); 9] = [
    ('、', '\u{FE11}'),
    ('。', '\u{FE12}'),
    ('「', '\u{FE41}'),
    ('」', '\u{FE42}'),
    ('ー', '\u{FE31}'),
    ('っ', '\u{E001}'),
    ('ゃ', '\u{E002}'),
    ('ゅ', '\u{E003}'),
    ('ょ', '\u{E004}'),
];

/// A face with a glyph for every character shown here but white space, a box of its own size
/// and an em wide.
static KANA: LazyLock<Face> = LazyLock::new(|| {
    let mut all: Vec<char> = TALE.chars().chain(OTHERS.chars()).collect();
    all.extend('ぁ'..='ん');
    all.extend(FORMS.map(|(_, form)| form));
    all.sort_unstable();
    all.dedup();
    Face::covering("Kana", &all.into_iter().collect::<String>(), 1000)
});

/// The glyph of `c`, along a line or down a column.
fn glyph_of(c: char, is_down: bool) -> u16 {
    let form = FORMS.iter().find(|(of, _)| *of == c && is_down);
    let c = form.map_or(c, |(_, form)| *form);
    KANA.glyph_of(c)
        .unwrap_or_else(|| panic!("no glyph for {c}"))
}

/// The program of that face, whose tables say which glyphs go down a column.
static WHOLE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let forms = FORMS.map(|(c, _)| (glyph_of(c, false), glyph_of(c, true)));
    with_vertical_forms(&KANA.truetype(), &forms)
});

/// `face`, a TrueType program, with a `GSUB` whose `vert` has the second of each of `forms`
/// for the first.
fn with_vertical_forms(face: &[u8], forms: &[(u16, u16)]) -> Vec<u8> {
    let read = Sfnt::parse(face).expect("the face reads");
    let tables = [
        *b"OS/2", *b"cmap", *b"glyf", *b"head", *b"hhea", *b"hmtx", *b"loca", *b"maxp", *b"name",
        *b"post",
    ];
    let mut tables = tables
        .map(|tag| {
            let table = read.table(u32::from_be_bytes(tag)).expect("a table");
            (tag, table.to_vec())
        })
        .to_vec();
    let mut forms = forms.to_vec();
    forms.sort_unstable();
    let count = u16::try_from(forms.len()).expect("a few");
    let words = |of: &[u16]| {
        of.iter()
            .flat_map(|word| word.to_be_bytes())
            .collect::<Vec<u8>>()
    };
    // One script and its one language, which has the one feature.
    let scripts = [
        words(&[1]),
        b"DFLT".to_vec(),
        words(&[8, 4, 0, 0, 0xFFFF, 1, 0]),
    ]
    .concat();
    let features = [words(&[1]), b"vert".to_vec(), words(&[8, 0, 1, 0])].concat();
    // One lookup of one subtable: each glyph for another (type 1, format 2).
    let mut lookups = words(&[1, 4, 1, 0, 1, 8, 2, 6 + 2 * count, count]);
    lookups.extend(words(&forms.iter().map(|(_, to)| *to).collect::<Vec<_>>()));
    lookups.extend(words(&[1, count]));
    lookups.extend(words(
        &forms.iter().map(|(from, _)| *from).collect::<Vec<_>>(),
    ));
    let after = |before: usize, table: &[u8]| before + table.len();
    let first = 10;
    let second = after(first, &scripts);
    let third = after(second, &features);
    let offsets = [first, second, third].map(|at| u16::try_from(at).expect("it is small"));
    let header = words(&[1, 0, offsets[0], offsets[1], offsets[2]]);
    tables.push((*b"GSUB", [header, scripts, features, lookups].concat()));
    sfnt(0x0001_0000, tables)
}

/// That face, handed over with an edit.
fn whole() -> Vec<FontMetrics> {
    vec![FontMetrics::from_bytes(WHOLE.clone()).expect("the face reads")]
}

/// Whether a column may end between `before` and `after` (UAX #14): none begins with a mark
/// that ends something, a small kana or a long vowel, and none ends in a bracket that opens;
/// and a word of letters or figures is not parted.
fn parts(before: char, after: char) -> bool {
    let is_word = before.is_ascii_alphanumeric() && after.is_ascii_alphanumeric();
    !"、。」っゃゅょー".contains(after) && before != '「' && !is_word
}

/// Shows `line` in `/K0` at 10 points down a column whose middle is at `x`, from `y` on: each
/// character from where the one before it ends, or `long` ems of them all, the places
/// the column could end at each as much wider.
fn show(page: &mut PageBuilder, (x, y): (f64, f64), line: &str, long: Option<usize>) {
    let characters: Vec<char> = line.chars().collect();
    let glyphs = line.char_indices().map(|(at, c)| Glyph {
        id: glyph_of(c, true),
        text: &line[at..at + c.len_utf8()],
    });
    let glyphs: Vec<Glyph<'_>> = glyphs.collect();
    let places = characters.windows(2).filter(|pair| parts(pair[0], pair[1]));
    let (left, places) = match long {
        Some(long) => (long as f64 - glyphs.len() as f64, places.count()),
        None => (0.0, 0),
    };
    if places == 0 {
        assert!(page.glyphs(b"K0", 10.0, x, y, &glyphs));
        return;
    }
    let (mut y, mut before) = (y, None);
    for (glyph, c) in glyphs.into_iter().zip(characters) {
        if before.is_some_and(|before| parts(before, c)) {
            y -= 10.0 * left / places as f64;
        }
        assert!(page.glyphs(b"K0", 10.0, x, y, &[glyph]));
        y -= 10.0;
        before = Some(c);
    }
}

/// `text` in the columns UAX #14 has of it where each holds `cells` characters, or as many as
/// nothing parts.
fn broken(text: &str, cells: usize) -> Vec<String> {
    let text: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut from = 0;
    while from < text.len() {
        let most = (from + cells).min(text.len());
        let ends = |to: &usize| *to == text.len() || parts(text[*to - 1], text[*to]);
        let to = (from + 1..=most).rev().find(ends);
        let to = to.or_else(|| (most..=text.len()).find(ends));
        let to = to.expect("it ends");
        lines.push(text[from..to].iter().collect());
        from = to;
    }
    lines
}

/// Where the column `at` begins, each 16 points to the left of the one before it.
fn head(at: usize) -> (f64, f64) {
    (300.0 - 16.0 * at as f64, 380.0)
}

/// A document of one page the builder drew by `draw`, with the face for `/K0`, which goes
/// down a column.
fn document(draw: impl FnOnce(&mut PageBuilder)) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"K0", b"Kana", &WHOLE));
    builder.add_page(400.0, 400.0, draw);
    authored("a page of columns", down(&builder.finish()))
}

/// Draws `lines` down columns, one beside another.
fn columns<T: AsRef<str>>(page: &mut PageBuilder, lines: &[T]) {
    for (at, line) in lines.iter().enumerate() {
        show(page, head(at), line.as_ref(), None);
    }
}

/// The same, all but the last as long as `long` characters.
fn filled<T: AsRef<str>>(page: &mut PageBuilder, lines: &[T], long: usize) {
    for (at, line) in lines.iter().enumerate() {
        let long = (at + 1 < lines.len()).then_some(long);
        show(page, head(at), line.as_ref(), long);
    }
}

/// What the first page of `document` is extracted as, column by column.
fn extracted(document: &Document) -> Vec<String> {
    text(document, 0).lines().map(str::to_owned).collect()
}

/// The texts of the paragraphs of `page`.
fn says(page: &PageObjects) -> Vec<&str> {
    let paragraphs = page.paragraphs().iter();
    paragraphs.map(|paragraph| &*paragraph.text).collect()
}

/// `document` with its paragraph at `index` saying `text`, with `faces` at hand; and what was
/// told of it.
#[track_caller]
fn given(
    label: &str,
    document: &Document,
    (index, text): (usize, &str),
    faces: &[FontMetrics],
) -> (Document, Edited) {
    let mut editor = document.editor();
    let page = read(&editor, 0);
    let area = longer(&page.paragraphs()[index], BELOW);
    let edits = [ParagraphEdit::new(index, text).in_area(area)];
    let edited = edit_paragraphs(&mut editor, &page, &edits, faces);
    let edited = edited.unwrap_or_else(|refused| panic!("{label}: {refused}"));
    (saved(label, &editor), edited)
}

/// The characters `document`'s first page shows and where each stands, a column after another
/// from the right and each from the top.
fn stands(document: &Document) -> Vec<(String, (f64, f64))> {
    let mut glyphs: Vec<Shown> = shown(document, 0);
    let place = |glyph: &Shown| [-glyph.at.0, -glyph.at.1].map(|at| (at * 1e3).round());
    glyphs.sort_by(|a, b| {
        let ([x0, y0], [x1, y1]) = (place(a), place(b));
        x0.total_cmp(&x1).then(y0.total_cmp(&y1))
    });
    let glyphs = glyphs.into_iter().map(|glyph| (glyph.text, glyph.at));
    glyphs.collect()
}

/// Asserts that every character `document` shows stands where `other` has it.
#[track_caller]
fn stands_as(label: &str, document: &Document, other: &Document) {
    let (is, set) = (stands(document), stands(other));
    assert_eq!(is.len(), set.len(), "{label}");
    for (is, set) in is.iter().zip(&set) {
        let ((x, y), (to, up)) = (is.1, set.1);
        let there = (x - to).abs() < 0.01 && (y - up).abs() < 0.01;
        assert!(there && is.0 == set.0, "{label}: {is:?} is not {set:?}");
    }
}

/// **A paragraph whose text goes down columns is edited as any other**: a vertical Japanese
/// paragraph extracts as the new text and draws inside its box, column for column where UAX
/// #14 has them end, from the right to the left. Each character stands where typeset text
/// has it, in the glyph it has down a column, in the paragraph's own font: also one that did
/// not have it. The element that claimed the paragraph claims the new text.
#[test]
fn vertical_paragraphs_edit() {
    for is_tagged in [true, false] {
        let set = |lines: &[String]| {
            document(|page| match is_tagged {
                true => page.tagged(b"P", |page| columns(page, lines)),
                false => columns(page, lines),
            })
        };
        for cells in [12, 9] {
            let lines = broken(TALE, cells);
            let was = set(&lines);
            let page = read(&was.editor(), 0);
            let [paragraph] = page.paragraphs() else {
                panic!("one paragraph of {:?}", says(&page));
            };
            assert_eq!(paragraph.text, TALE);
            assert_eq!(paragraph.element.is_some(), is_tagged);
            let (x0, y0, x1, y1) = paragraph.area.bounds();
            for new in [
                // Of what the font has, on as many columns and on fewer.
                TALE.replace("あるところに", "山のところに"),
                TALE.replace("おばあさんは", ""),
                TALE.replace("むかしむかし、", ""),
                TALE.replace("さんと", "さん、"),
                // Of what it has not.
                TALE.replace("しばかりに", "木をとりに"),
                TALE.replace("川へ", "「川」へ"),
                TALE.replace("しばかり", "カーっゃ"),
                TALE.replace("あるところに", "AB町に"),
                format!("{}犬。", &TALE[..TALE.len() - '。'.len_utf8()]),
            ] {
                let label = format!("{is_tagged}, {cells}: {new}");
                let (is, edited) = given(&label, &was, (0, &new), &whole());
                assert_eq!(edited.warnings, [], "{label}");
                let lines = broken(&new, cells);
                assert_eq!(extracted(&is), lines, "{label}");
                let page = read(&is.editor(), 0);
                assert_eq!(says(&page), [&*new], "{label}");
                assert_eq!(fonts(&is.editor(), 0).len(), 1, "{label}");
                if is_tagged {
                    let tree = is.page(0).expect("the page").structured_text();
                    let mut nodes = tree.expect("a tree").nodes.into_iter();
                    let node = nodes.find(|node| node.raw_type == "P").expect("a P");
                    assert_eq!(node.text, new, "{label}");
                }
                for glyph in shown(&is, 0) {
                    // An ideograph's cell goes 0.88 of an em up from its origin (9.7.4.3), and
                    // the box a reader has of it 0.8.
                    let inside = |(x, y): (f64, f64)| {
                        let y = y + 0.8;
                        (x0..=x1).contains(&x) && (y0 - 1e-6..=y1 + 1e-6).contains(&y)
                    };
                    assert!(inside(glyph.at) && inside(glyph.to), "{label}: {glyph:?}");
                }
                stands_as(&label, &is, &set(&lines));
            }
        }
    }
}

/// **A mark is drawn as it is down a column**, in another corner of its cell or turned, and
/// not as along a line: by the glyph the paragraph shows it by, by one the font has a code
/// for that is not the one its program has for the character by itself, or by one of a face
/// at hand that has such a glyph. Where nothing at hand has one the font's own does, as it
/// is along a line.
#[test]
fn a_mark_is_drawn_as_it_is_down_a_column() {
    let line = |text: &str, forms: &[char]| -> Vec<(u16, String)> {
        let glyph = |c: char| (glyph_of(c, forms.contains(&c)), c.to_string());
        text.chars().map(glyph).collect()
    };
    let draw = |page: &mut PageBuilder, font: &[u8], (x, y): (f64, f64), of: &[(u16, String)]| {
        let glyphs = of.iter().map(|(id, text)| Glyph { id: *id, text });
        assert!(page.glyphs(font, 10.0, x, y, &glyphs.collect::<Vec<Glyph<'_>>>()));
    };
    // A paragraph with none of them, and what else the page shows, which is none of it.
    let was = |others: &[(char, bool)]| {
        document(|page| {
            page.tagged(b"P", |page| {
                draw(page, b"K0", head(0), &line("はなととりと", &[]));
                draw(page, b"K0", head(1), &line("やまかわ", &[]));
            });
            page.tagged(b"P", |page| {
                for (at, (c, is_down)) in others.iter().enumerate() {
                    let own = [(glyph_of(*c, *is_down), c.to_string())];
                    draw(page, b"K0", head(4 + at), &own);
                }
            });
        })
    };
    let expected = |forms: &[char], others: &[(char, bool)]| {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"K0", b"Kana", &WHOLE));
        builder.add_page(400.0, 400.0, |page| {
            draw(page, b"K0", head(0), &line("はなととりと", &[]));
            draw(page, b"K0", head(1), &line("やま、かわ", forms));
            for (at, (c, is_down)) in others.iter().enumerate() {
                let own = [(glyph_of(*c, *is_down), c.to_string())];
                draw(page, b"K0", head(4 + at), &own);
            }
        });
        down(&builder.finish())
    };
    let plain = || vec![FontMetrics::from_bytes(KANA.truetype()).expect("the face reads")];
    let is_bundled = cfg!(feature = "bundled-fonts");
    type Case<'c> = (&'c str, &'c [(char, bool)], Vec<FontMetrics>, bool);
    let cases: [Case<'_>; 5] = [
        // The font has a code for each, the lower one for a line.
        (
            "by the other of two codes",
            &[('、', false), ('、', true)],
            Vec::new(),
            true,
        ),
        ("by that of a column", &[('、', true)], Vec::new(), true),
        // The face it was cut from says which it is, and the font gains it.
        (
            "by the face it is cut from",
            &[('、', false)],
            whole(),
            true,
        ),
        // That face has no other.
        ("by that of a line", &[('、', false)], plain(), false),
        // There is no face.
        (
            "by that of a line still",
            &[('、', false)],
            Vec::new(),
            false,
        ),
    ];
    let new = "はなととりとやま、かわ";
    for (label, others, faces, is_down) in cases {
        let was = was(others);
        let (is, edited) = given(label, &was, (0, new), &faces);
        assert_eq!(
            extracted(&is)[..2],
            ["はなととりと", "やま、かわ"],
            "{label}"
        );
        // What the build carries has one.
        if is_bundled && !is_down && faces.is_empty() {
            let [FaceWarning::Fallback { text, .. }] = &edited.warnings[..] else {
                panic!("{label}: {:?}", edited.warnings);
            };
            assert_eq!(text, "、", "{label}");
            continue;
        }
        assert_eq!(edited.warnings, [], "{label}");
        let forms: &[char] = if is_down { &['、'] } else { &[] };
        draws_as(label, &is, &expected(forms, others));
    }

    // Another face at hand that has one lends it.
    let label = "by another face";
    let others = [('、', false)];
    let other = Face::covering("Other", "、\u{FE11}", 1000);
    let of = |c: char| other.glyph_of(c).expect("a glyph");
    let form = of('\u{FE11}');
    let other = with_vertical_forms(&other.truetype(), &[(of('、'), form)]);
    let faces = [FontMetrics::from_bytes(other.clone()).expect("the face reads")];
    let (is, edited) = given(label, &was(&others), (0, new), &faces);
    let [FaceWarning::Fallback { text, face, .. }] = &edited.warnings[..] else {
        panic!("{:?}", edited.warnings);
    };
    assert_eq!((&**text, &**face), ("、", "Other"));
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"K0", b"Kana", &WHOLE));
    assert!(builder.add_cid_font(b"K1", b"Other", &other));
    builder.add_page(400.0, 400.0, |page| {
        let (x, y) = head(1);
        draw(page, b"K0", head(0), &line("はなととりと", &[]));
        draw(page, b"K0", (x, y), &line("やま", &[]));
        draw(page, b"K1", (x, y - 20.0), &[(form, "、".to_owned())]);
        draw(page, b"K0", (x, y - 30.0), &line("かわ", &[]));
        draw(page, b"K0", head(4), &line("、", &[]));
    });
    draws_as(label, &is, &down(&builder.finish()));

    // Another font of the paragraph that shows one is asked before any face.
    let label = "by another font of the paragraph";
    let page = |shown: &str| {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"K0", b"Kana", &WHOLE));
        assert!(builder.add_cid_font(b"K1", b"Other", &other));
        builder.add_page(400.0, 400.0, |page| {
            page.tagged(b"P", |page| {
                draw(page, b"K0", head(0), &line("はなととりと", &[]));
                let (x, mut y) = head(1);
                for c in shown.chars() {
                    match c {
                        '、' => draw(page, b"K1", (x, y), &[(form, c.to_string())]),
                        c => draw(page, b"K0", (x, y), &line(&c.to_string(), &[])),
                    }
                    y -= 10.0;
                }
            });
        });
        down(&builder.finish())
    };
    let was = authored(label, page("やまか、は"));
    let new = "やま、か、は";
    let (is, edited) = given(label, &was, (0, &format!("はなととりと{new}")), &faces);
    assert_eq!(edited.warnings, [], "{label}");
    assert_eq!(extracted(&is), ["はなととりと", new], "{label}");
    draws_as(label, &is, &page(new));
}

/// **White space of a column that no font at hand has is read all the same** (14.9.4): the
/// character beside it states it, and what comes after it stands as far on as it is wide. A
/// text it stays in keeps it, and one it is taken out of has it no more.
#[test]
fn white_space_of_a_column_is_read_where_nothing_shows_it() {
    const FIRST: &str = "はなとりのいるまちに";
    let was = document(|page| page.tagged(b"P", |page| columns(page, &[FIRST, "やまかわのみず"])));
    for (new, wide) in [
        ("やま かわのみず", 0.25),
        ("やま\u{3000}かわのみず", 1.0),
        ("やまかわ の\u{3000}みず", 1.25),
        ("やまかわの みず", 0.25),
        ("木 かわのみず", 0.25),
        ("やまかわの 木", 0.25),
        ("木\u{3000}木 木", 1.25),
    ] {
        let all = |second: &str| format!("{FIRST}{second}");
        let (is, edited) = given(new, &was, (0, &all(new)), &whole());
        assert_eq!(edited.warnings, [], "{new}");
        assert_eq!(extracted(&is), [FIRST, new]);
        assert_eq!(says(&read(&is.editor(), 0)), [all(new)]);
        let second = shown(&is, 0).into_iter();
        let second = second.filter(|glyph| glyph.at.0 < head(0).0 - 1.0);
        let ends = second.map(|glyph| glyph.to.1 + 0.8);
        let cells = new.chars().filter(|c| !c.is_whitespace()).count() as f64;
        let long = (380.0 - ends.fold(f64::INFINITY, f64::min)) / 10.0;
        assert!((long - cells - wide).abs() < 0.01, "{new}: {long}");

        // Edited again: beside it, and without it.
        let beside = new.replace('み', "大");
        let (again, _) = given(new, &is, (0, &all(&beside)), &whole());
        assert_eq!(extracted(&again), [FIRST, &*beside], "{new}");
        assert_eq!(says(&read(&again.editor(), 0)), [all(&beside)], "{new}");
        let without: String = new.chars().filter(|c| !c.is_whitespace()).collect();
        let (again, _) = given(new, &is, (0, &all(&without)), &whole());
        assert_eq!(extracted(&again), [FIRST, &*without], "{new}");
    }

    // The same of a run given a text, and of a value.
    let mut editor = was.editor();
    let page = read(&editor, 0);
    let run = page.walk()[1].0.clone();
    let new = "やま かわ\u{3000}木";
    let edit = Edit::Text {
        object: run,
        text: new.to_owned(),
    };
    apply_with_faces(&mut editor, &page, &[edit], &whole()).expect("it is shown");
    assert_eq!(extracted(&saved("a run", &editor)), [FIRST, new]);

    for (find, value, reads) in [
        ("かわ", " 木\u{3000}木", "やま 木\u{3000}木のみず"),
        ("かわ", " ", "やま のみず"),
        ("やまか", "\u{3000}", "\u{3000}わのみず"),
        ("わのみず", "\u{3000} ", "やまか\u{3000} "),
    ] {
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let value = Placeholder::new(find, value);
        replace_placeholders(&mut editor, &page, &[value], &whole()).expect("it is shown");
        assert_eq!(extracted(&saved(reads, &editor)), [FIRST, reads]);
    }
    let mut editor = was.editor();
    let page = read(&editor, 0);
    let values = [("やま", " "), ("わ", "\u{3000}"), ("み", " ")];
    let values = values.map(|(find, value)| Placeholder::new(find, value));
    replace_placeholders(&mut editor, &page, &values, &whole()).expect("they are shown");
    let read = extracted(&saved("three values", &editor));
    assert_eq!(read, [FIRST, " か\u{3000}の ず"]);
}

/// **A column that is filled stays filled**: one whose characters are spread for it to end
/// where the others do has what is put into it spread so too, and what its characters stand
/// apart by is no white space.
#[test]
fn a_filled_column_stays_filled() {
    // Eleven characters where there is room for twelve and a kana may not begin a column.
    let lines = [
        "やまかわのみずはきよ",
        "くてはなとりがいて、",
        "みずのなかにもいる。",
    ];
    let was = document(|page| page.tagged(b"P", |page| filled(page, &lines, 12)));
    let page = read(&was.editor(), 0);
    let [paragraph] = page.paragraphs() else {
        panic!("one paragraph of {:?}", says(&page));
    };
    assert_eq!(paragraph.text, lines.concat());
    assert_eq!(paragraph.alignment, Alignment::Justify);

    let new = lines.concat().replace("とり", "犬");
    let (is, edited) = given("a filled column", &was, (0, &new), &whole());
    assert_eq!(edited.warnings, []);
    let lines = extracted(&is);
    assert_eq!(lines.concat(), new);
    let set = document(|page| page.tagged(b"P", |page| filled(page, &lines, 12)));
    stands_as("a filled column", &is, &set);
}

/// **A character of a column is drawn over the box it goes onto**, by a run that is drawn
/// after that, and a reader has the column in its order all the same.
#[test]
fn a_character_goes_over_the_box_it_goes_onto_in_a_column() {
    let (x, y) = head(0);
    let was = document(|page| {
        page.tagged(b"P", |page| {
            show(page, (x, y), "やまかわみず", None);
            // Behind the four that follow.
            page.raw(b"1 1 0 rg 294 280 12 40 re f 0 g\n");
            show(page, (x, y - 60.0), "はなとり", None);
        });
    });
    let new = "やまかわのみずはなと";
    let (is, edited) = given("a box", &was, (0, new), &whole());
    assert_eq!(edited.warnings, []);
    assert_eq!(extracted(&is), [new]);
    assert_eq!(says(&read(&is.editor(), 0)), [new]);
    let on: Vec<(String, bool)> = over_boxes(&is)
        .into_iter()
        .map(|(_, text, is_over)| (text, is_over))
        .collect();
    let expected = ["ず", "は", "な", "と"].map(|text| (text.to_owned(), true));
    assert_eq!(on, expected);
}

/// Numbers that come one after another (xorshift64), the same from one `seed` on every
/// target.
struct Chance(u64);

impl Chance {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % count as u64).expect("below a count")
    }

    /// `count` words after one another, with a mark after some.
    fn text(&mut self, count: usize) -> String {
        const WORDS: [&str; 14] = [
            "やま",
            "かわの",
            "みずは",
            "カタナ",
            "マーチ",
            "行った",
            "「大」",
            "町",
            "小さな家",
            "犬",
            "木",
            "きょう",
            "AB",
            "12",
        ];
        let mut out = String::new();
        for _ in 0..count {
            out += WORDS[self.below(WORDS.len())];
            out += ["", "", "", "、", "。"][self.below(5)];
        }
        out
    }
}

/// **Any change of a column's words reads back and stands where typeset text does.**
#[test]
fn any_change_of_a_column_reads_back() {
    for seed in 0..48 {
        let mut chance = Chance(seed * 0x9E37_79B9 + 1);
        let cells = 6 + chance.below(9);
        let (before, middle, after) = (chance.below(12), chance.below(4), chance.below(12));
        let parts = [1 + before, middle, after].map(|count| chance.text(count));
        let old = parts.concat();
        let lines = broken(&old, cells);
        let longest = lines.iter().map(|line| line.chars().count()).max();
        let longest = longest.expect("a column");
        // Of one column alone nothing tells how far from it the next is, and one that holds
        // what nothing parts is longer than there was room for.
        if lines.len() < 2 || longest > cells {
            continue;
        }
        let was = document(|page| page.tagged(b"P", |page| columns(page, &lines)));
        let count = chance.below(4);
        let new = [&*parts[0], &*chance.text(count), &*parts[2]].concat();
        if new == old {
            continue;
        }
        let label = format!("{seed}: {old} -> {new}");
        let lines = broken(&new, longest);
        if lines.iter().any(|line| line.chars().count() > longest) {
            continue;
        }
        let (is, edited) = given(&label, &was, (0, &new), &whole());
        assert_eq!(edited.warnings, [], "{label}");
        // A reader takes what two text objects show for one column up to half an em apart.
        assert_eq!(extracted(&is).concat(), new, "{label}");
        let page = read(&is.editor(), 0);
        assert_eq!(says(&page), [&*new], "{label}");
        let own = page.paragraphs()[0].lines.iter().map(|line| &*line.text);
        assert_eq!(own.collect::<Vec<_>>(), lines, "{label}");
        let set = document(|page| {
            page.tagged(b"P", |page| {
                match read(&was.editor(), 0).paragraphs()[0].alignment {
                    Alignment::Justify => filled(page, &lines, longest),
                    _ => columns(page, &lines),
                }
            });
        });
        stands_as(&label, &is, &set);
    }
}
