//! A document's outline and its settings as [`DocumentEditor`] and
//! [`DocumentBuilder`] write them and [`Document`] reads them back.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::bookmarks::{
    self, GenerateOptions, Heading, HeadingSource, OutlineFormat, Unwritten,
};
use tinker_pdf::{
    DestKind, Destination, Document, DocumentBuilder, DocumentEditor, MarkInfo, OutlineEntry,
    OutlineItem, OutlineStyle, PageArrangement, PageMode, StructElement, StructKid, Target,
    TextPage, WriteMode, WriteOptions,
};
use tinker_pdf_cos::settings;

/// A document this engine did not write, with an outline of its own.
const FIXTURE: &[u8] = include_bytes!("../../../testdata/outline-3level.pdf");

/// How a save writes the document, both ways there are.
const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

fn mode(mode: WriteMode) -> WriteOptions {
    WriteOptions {
        mode,
        ..WriteOptions::default()
    }
}

/// The colours a title is given: none, the ends of the range, each component by
/// itself and some between, to the last digit a file states.
const COLORS: [Option<[f64; 3]>; 9] = [
    None,
    Some([0.0, 0.0, 0.0]),
    Some([1.0, 1.0, 1.0]),
    Some([1.0, 0.0, 0.0]),
    Some([0.0, 1.0, 0.0]),
    Some([0.0, 0.0, 1.0]),
    Some([0.2, 0.4, 0.6]),
    Some([0.5, 0.123456, 0.999999]),
    Some([0.000001, 0.25, 0.75]),
];

/// An entry in every style there is: a colour with each setting of the bits of
/// `/F`. Under each stands one that has the style of the next.
fn in_every_style() -> Vec<OutlineEntry> {
    let mut styles = Vec::new();
    for color in COLORS {
        for (italic, bold) in [(false, false), (true, false), (false, true), (true, true)] {
            styles.push(OutlineStyle {
                color,
                italic,
                bold,
            });
        }
    }
    let entry = |at: usize, open: bool, children: Vec<OutlineEntry>| OutlineEntry {
        title: format!("{at}"),
        target: Some(Target::Page {
            index: 0,
            view: DestKind::Fit,
        }),
        style: styles[at % styles.len()],
        open,
        children,
    };
    let every = 0..styles.len();
    every
        .map(|at| entry(at, at % 2 == 0, vec![entry(at + 1, false, Vec::new())]))
        .collect()
}

/// Holds `read` to be `written`: the titles, the styles, what is open and what is
/// under what.
fn same(read: &[OutlineItem], written: &[OutlineEntry]) {
    assert_eq!(read.len(), written.len());
    for (read, written) in read.iter().zip(written) {
        assert_eq!(read.title, written.title);
        assert_eq!(read.style, written.style, "{}", written.title);
        assert_eq!(read.open, written.open, "{}", written.title);
        same(&read.children, &written.children);
    }
}

/// A title's colour (`/C`) and each bit of its style (`/F`) read back as they
/// were written, by the builder and by the editor, over an outline and over
/// none (12.3.3, Tables 153 and 154).
#[test]
fn colour_and_style_round_trip() {
    let entries = in_every_style();
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    let plain = builder.finish();
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    assert!(builder.set_outline(entries.clone()));
    let built = written_support::authored("an outline in every style", builder.finish());
    same(&built.outline(), &entries);

    for input in [&plain[..], FIXTURE] {
        let document = Document::open(input).expect("it opens");
        let mut editor = document.editor();
        assert!(editor.set_outline(&entries));
        for how in MODES {
            let bytes = editor.save(&mode(how));
            let saved = written_support::rewritten("a styled outline", input, &bytes);
            same(&saved.outline(), &entries);
        }
    }
}

/// A colour that is not one is refused before anything is written, wherever in
/// the tree it is, and the outline there was stays.
#[test]
fn a_colour_outside_the_range_is_refused() {
    let document = Document::open(FIXTURE).expect("it opens");
    let had = document.outline();
    for component in [-0.001, 1.001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for place in 0..3 {
            let mut color = [0.5; 3];
            color[place] = component;
            let entries = || {
                vec![OutlineEntry {
                    title: "over it".to_string(),
                    children: vec![OutlineEntry {
                        title: "colourful".to_string(),
                        style: OutlineStyle {
                            color: Some(color),
                            ..OutlineStyle::default()
                        },
                        ..OutlineEntry::default()
                    }],
                    ..OutlineEntry::default()
                }]
            };
            assert!(!DocumentBuilder::new().set_outline(entries()), "{color:?}");
            let mut editor = document.editor();
            assert!(!editor.set_outline(&entries()), "{color:?}");
            assert!(!editor.is_dirty(), "{color:?}");
            let saved = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
            assert_eq!(saved.outline(), had);
        }
    }
}

/// The forms an outline is written in as text.
const FORMATS: [OutlineFormat; 2] = [OutlineFormat::Json, OutlineFormat::Text];

/// A document of three pages with an outline of every kind of place there is, in
/// colours and styles, some of it open, with titles that are not easy to write.
fn every_place() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for _ in 0..3 {
        builder.add_page(200.0, 300.0, |_| {});
    }
    assert!(builder.add_named_destination(b"up \xfc%", 1, DestKind::FitB));
    let entry = |title: &str, target: Target| OutlineEntry {
        title: title.to_string(),
        target: Some(target),
        ..OutlineEntry::default()
    };
    let views = [
        DestKind::Fit,
        DestKind::FitB,
        DestKind::FitH { top: Some(210.5) },
        DestKind::FitV { left: None },
        DestKind::FitBH { top: None },
        DestKind::FitBV { left: Some(-3.0) },
        DestKind::FitR {
            left: 1.0,
            bottom: 2.25,
            right: 30.0,
            top: 40.0,
        },
        DestKind::Xyz {
            left: Some(0.0),
            top: Some(299.123456),
            zoom: None,
        },
        DestKind::Xyz {
            left: None,
            top: None,
            zoom: Some(2.5),
        },
    ];
    let views = (0u32..).zip(views).map(|(at, view)| {
        let index = at % 3;
        entry(&format!("{at}"), Target::Page { index, view })
    });
    let styled = OutlineStyle {
        color: Some([0.1, 0.0, 1.0]),
        italic: true,
        bold: true,
    };
    assert!(builder.set_outline(vec![
        OutlineEntry {
            title: "\u{dc}bersicht\t\u{4e00}\n\"\u{1F600}\"".to_string(),
            open: true,
            children: views.collect(),
            style: styled,
            ..OutlineEntry::default()
        },
        OutlineEntry {
            title: " \"quoted\" ".to_string(),
            children: vec![OutlineEntry {
                children: vec![
                    entry(
                        "",
                        Target::Uri("https://example.org/a?b=%20&c=\u{fc}#d".into())
                    ),
                    entry("3", Target::Named(b"up \xfc%".to_vec())),
                ],
                ..OutlineEntry::default()
            }],
            ..OutlineEntry::default()
        },
    ]));
    builder.finish()
}

/// An outline written as text and read from it is the outline it was, with every
/// title, destination, colour and style, and is that in the document it is set in.
#[test]
fn outlines_export_and_import() {
    for input in [every_place(), FIXTURE.to_vec()] {
        let document = Document::open(&input[..]).expect("it opens");
        let read = bookmarks::of(&document);
        assert_eq!(read.left_out, []);
        same(&document.outline(), &read.entries);
        for format in FORMATS {
            let text = bookmarks::export(&read.entries, format);
            let entries = bookmarks::import(&text, format).expect("it was exported");
            assert_eq!(entries, read.entries, "{text}");

            let mut editor = document.editor();
            assert!(editor.set_outline(&[]), "it had none");
            assert!(editor.set_outline(&entries));
            for how in MODES {
                let bytes = editor.save(&mode(how));
                let saved = written_support::rewritten("an imported outline", &input[..], &bytes);
                assert_eq!(saved.outline(), document.outline(), "{format:?} {how:?}");
            }
        }
    }
}

/// What an outline says that its entries cannot is told, each with whose it is, and
/// what they can say they do.
#[test]
fn what_an_outline_says_beside_its_entries_is_told() {
    let item = |more: &str| format!("<< /Parent 4 0 R {more} >>").into_bytes();
    let document = Document::open(raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 99 99] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
        b"<< /Type /Outlines /First 5 0 R /Last 15 0 R /Count 11 >>".to_vec(),
        // A page by its place, and one there is not.
        item("/Title (place) /Next 6 0 R /Dest [0 /FitH 50]"),
        item("/Title (away) /Next 7 0 R /Dest [7 /Fit] /First 16 0 R /Last 16 0 R /Count 1"),
        item("/Title (gone) /Next 8 0 R /Dest [20 0 R /Fit]"),
        // Another document's, and what is done after going there.
        item(
            "/Title (other) /Next 9 0 R /A << /S /GoToR /F (b.pdf) /D [0 /Fit] \
             /Next [<< /S /JavaScript /JS (1) >> << /S /Named /N /NextPage >>] >>",
        ),
        // A chain that begins with a place, and comes back to itself.
        item("/Title (chain) /Next 10 0 R /A 17 0 R"),
        item("/Title (both) /Next 11 0 R /Dest [3 0 R /Fit] /A << /S /Launch /F (a) >>"),
        item("/Title (element) /Next 12 0 R /Dest [3 0 R /Fit] /SE 21 0 R /X-Mine 1"),
        item("/Title (octets) /Next 13 0 R /A << /S /URI /URI (http://a/\\374 b\\r) >>"),
        item("/Title (empty) /Next 14 0 R /A << /S /URI /URI () >>"),
        item("/Title (nameless) /Next 15 0 R /Dest ()"),
        item("/Title (nothing) /A << /S /GoTo >>"),
        item("/Title (under) /A << /S /Hide /T (a) >>"),
        b"<< /S /GoTo /D [3 0 R /Fit] /Next << /S /URI /URI (x:y) /Next 17 0 R >> >>".to_vec(),
    ]))
    .expect("it opens");
    let read = bookmarks::of(&document);

    let here = |view| Some(Target::Page { index: 0, view });
    let uri = Some(Target::Uri("http://a/%FC%20b%0D".to_string()));
    let targets: Vec<(&str, Option<Target>)> = read
        .entries
        .iter()
        .map(|entry| (entry.title.as_str(), entry.target.clone()))
        .collect();
    let expected = [
        ("place", here(DestKind::FitH { top: Some(50.0) })),
        ("away", None),
        ("gone", None),
        ("other", None),
        ("chain", here(DestKind::Fit)),
        ("both", here(DestKind::Fit)),
        ("element", here(DestKind::Fit)),
        ("octets", uri),
        ("empty", None),
        ("nameless", None),
        ("nothing", None),
    ];
    assert_eq!(targets, expected);

    let action = |kind: &str| Unwritten::Action(kind.as_bytes().to_vec());
    let told: Vec<(&[usize], &str, Unwritten)> = read
        .left_out
        .iter()
        .map(|left| (&left.place[..], left.title.as_str(), left.what.clone()))
        .collect();
    let expected: [(&[usize], &str, Unwritten); 13] = [
        (&[1], "away", Unwritten::NoPage),
        (&[1, 0], "under", action("Hide")),
        (&[2], "gone", Unwritten::NoPage),
        (&[3], "other", action("GoToR")),
        (&[3], "other", action("JavaScript")),
        (&[3], "other", action("Named")),
        (&[4], "chain", action("URI")),
        (&[5], "both", action("Launch")),
        (&[6], "element", Unwritten::Entry(b"SE".to_vec())),
        (&[6], "element", Unwritten::Entry(b"X-Mine".to_vec())),
        (&[8], "empty", Unwritten::Nowhere),
        (&[9], "nameless", Unwritten::Nowhere),
        (&[10], "nothing", Unwritten::Nowhere),
    ];
    assert_eq!(told, expected);

    // The entries are an outline all the same.
    let mut editor = document.editor();
    assert!(editor.set_outline(&read.entries));
    let saved = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    same(&saved.outline(), &read.entries);
    let first = saved.outline().swap_remove(0).destination;
    assert!(matches!(
        first,
        Some(Destination::Explicit {
            page_index: Some(0),
            kind: DestKind::FitH { top: Some(top) },
            ..
        }) if top == 50.0
    ));
}

/// Every committed book, by its name: the ones of `tests/epub` and `testdata/formats`.
fn books() -> Vec<(String, Vec<u8>)> {
    let here = env!("CARGO_MANIFEST_DIR");
    let mut books = Vec::new();
    for dir in ["tests/epub", "../../testdata/formats"] {
        for file in std::fs::read_dir(format!("{here}/{dir}")).expect("the books") {
            let path = file.expect("a file").path();
            let is_book = path
                .extension()
                .is_some_and(|extension| extension == "epub" || extension == "fb2");
            if is_book {
                let name = path.file_name().expect("a name").to_string_lossy();
                books.push((name.into_owned(), std::fs::read(&path).expect("the book")));
            }
        }
    }
    books.sort();
    books
}

/// A heading that a structure tree tags.
#[derive(Clone, Debug, PartialEq)]
struct Tagged {
    level: u8,
    /// The characters that are drawn for it, but for white space.
    says: String,
    /// The page of the first of them and the upper left corner of its line there.
    at: Option<(u32, f64, f64)>,
}

/// Adds the marked content under `element` to `content`: each its page and its number.
fn content(element: &StructElement, content: &mut Vec<(u32, u32)>) {
    for kid in &element.kids {
        match kid {
            StructKid::Element(element) => self::content(element, content),
            StructKid::Content {
                page: Some(page),
                mcid,
                stream: None,
                ..
            } => content.push((*page, *mcid)),
            _ => {}
        }
    }
}

/// The headings of a document as its structure tree tags them, read from the tree and
/// from the text of the pages and from nothing that makes an outline.
fn tagged(document: &Document) -> Vec<Tagged> {
    let tree = document.structure().expect("a converted book is tagged");
    let page = |index| document.page(index).expect("the page").text();
    let pages: Vec<TextPage> = (0..document.page_count()).map(page).collect();
    let mut headings = Vec::new();
    for element in tree.elements() {
        let level = match element.standard_type.strip_prefix('H').map(str::parse) {
            Some(Ok(level)) => level,
            _ => continue,
        };
        let mut heading = Tagged {
            level,
            says: String::new(),
            at: None,
        };
        let mut of = Vec::new();
        content(element, &mut of);
        for (page, mcid) in of {
            for line in pages[page as usize].lines() {
                let chars = line.chars.iter();
                let chars: Vec<_> = chars.filter(|c| c.mcid == Some(mcid)).collect();
                let text: String = chars.iter().map(|c| c.text.as_str()).collect();
                heading
                    .says
                    .extend(text.chars().filter(|c| !c.is_whitespace()));
                if heading.at.is_none() && !text.trim().is_empty() {
                    let bounds = chars.iter().map(|c| c.quad.bounds());
                    let corner = bounds.fold((f64::MAX, f64::MIN), |(left, top), (x, _, _, y)| {
                        (left.min(x), top.max(y))
                    });
                    heading.at = Some((page, corner.0, corner.1));
                }
            }
        }
        if !heading.says.is_empty() {
            headings.push(heading);
        }
    }
    headings
}

/// `heading` as [`tagged`] has one.
fn as_tagged(heading: &Heading) -> Tagged {
    let at = heading.target.as_ref().map(|target| match target {
        Target::Page {
            index,
            view:
                DestKind::Xyz {
                    left: Some(left),
                    top: Some(top),
                    zoom: None,
                },
        } => (*index, *left, *top),
        other => panic!("a heading goes to a place on a page, not to {other:?}"),
    });
    Tagged {
        level: heading.level,
        says: heading
            .title
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect(),
        at,
    }
}

/// The entries of an outline, each with the title of the one it is under and its own,
/// in the order they are read.
fn read_through(entries: &[OutlineEntry], under: &str, all: &mut Vec<(String, String)>) {
    for entry in entries {
        assert_eq!(entry.open, !entry.children.is_empty(), "{}", entry.title);
        all.push((under.to_string(), entry.title.clone()));
        read_through(&entry.children, &entry.title, all);
    }
}

/// The outline generated for a book is its tagged headings: each in its place, going to
/// where it is, under the nearest one before it that is of a level above its own, and
/// said to be the document's own.
#[cfg(feature = "epub")]
#[test]
fn a_generated_outline_matches_the_tagged_headings() {
    let books = books();
    assert!(books.len() > 9, "{}", books.len());
    let mut most = 0;
    for (name, bytes) in books {
        let document = Document::open(bytes).expect(&name);
        let expected = tagged(&document);
        let made = bookmarks::generate(&document, &GenerateOptions::default());
        let headings: Vec<Tagged> = made.headings.iter().map(as_tagged).collect();
        assert_eq!(headings, expected, "{name}");
        let is_stated = |heading: &Heading| heading.source == HeadingSource::Stated;
        assert!(made.headings.iter().all(is_stated), "{name}");

        // Under the nearest before it of a level above its own.
        let levels: Vec<u8> = expected.iter().map(|heading| heading.level).collect();
        let nested = levels.iter().enumerate().map(|(at, level)| {
            let above = levels[..at].iter().rposition(|above| above < level);
            let title = |at: usize| made.headings[at].title.clone();
            (above.map(title).unwrap_or_default(), title(at))
        });
        let mut entries = Vec::new();
        read_through(&made.entries, "", &mut entries);
        assert_eq!(entries, nested.collect::<Vec<_>>(), "{name}");
        most = most.max(entries.len());

        // As deep as is asked for and no deeper.
        let options = GenerateOptions {
            levels: 1,
            ..GenerateOptions::default()
        };
        let made = bookmarks::generate(&document, &options);
        let first = expected.into_iter().filter(|heading| heading.level == 1);
        let headings: Vec<Tagged> = made.headings.iter().map(as_tagged).collect();
        assert_eq!(headings, first.collect::<Vec<_>>(), "{name}");

        // And it is an outline of the document.
        let mut editor = document.editor();
        assert!(editor.set_outline(&made.entries), "{name}");
        let input = document.cos().bytes().to_vec();
        let bytes = editor.save(&WriteOptions::default());
        let saved = written_support::rewritten("a generated outline", &input[..], &bytes);
        same(&saved.outline(), &made.entries);
    }
    assert!(most > 5, "a book of more than a few headings: {most}");
}

/// The headings of a book read as one with no tags are inferred from how large its text
/// is set, and said to be: the ones it tags, at their levels and in their places, and
/// those of a story that tags none.
#[cfg(feature = "epub")]
#[test]
fn headings_are_inferred_where_there_are_no_tags() {
    let options = GenerateOptions {
        hide_structure: true,
        ..GenerateOptions::default()
    };
    let mut untagged = 0;
    for (name, bytes) in books() {
        let document = Document::open(bytes).expect(&name);
        let made = bookmarks::generate(&document, &options);
        let is_inferred = |heading: &Heading| heading.source == HeadingSource::Inferred;
        assert!(made.headings.iter().all(is_inferred), "{name}");
        if name == "story.fb2" {
            let said = made.headings.iter();
            let said: Vec<_> = said.map(|one| (one.level, &*one.title)).collect();
            assert_eq!(tagged(&document), []);
            let expected = [(1, "A Short Story"), (2, "The Beginning"), (1, "Notes")];
            assert_eq!(said, expected);
            untagged += 1;
            continue;
        }
        let headings: Vec<Tagged> = made.headings.iter().map(as_tagged).collect();
        assert_eq!(headings, tagged(&document), "{name}");
    }
    assert_eq!(untagged, 1);
}

/// A document of one page for each of `pages`, its content, in Helvetica and its bold.
/// The ones that are `true` have what they show in the structure tree that `elements` are,
/// numbered from 20, the first the root.
fn drawn(pages: &[(bool, &str)], elements: &[&str]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len())
        .map(|at| format!("{} 0 R", 5 + 2 * at))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 20 0 R /MarkInfo << /Marked true >> >>"
            .to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
    ];
    for (at, (is_tagged, content)) in pages.iter().enumerate() {
        let parents = match is_tagged {
            true => format!("/StructParents {at}"),
            false => String::new(),
        };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] {parents} \
                 /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                6 + 2 * at
            )
            .into_bytes(),
        );
        objects.push(raw_stream("", content.as_bytes()));
    }
    objects.resize(19, b"null".to_vec());
    objects.extend(elements.iter().map(|element| element.as_bytes().to_vec()));
    raw_pdf(&objects)
}

/// A heading with no level of its own has the one of the sections it is in, and a page that
/// no tag speaks of has its headings by how they are set, in the place of the page: larger
/// than its text, each size a level, or in bold on a line over a text, and nothing that ends
/// as a sentence does or has no letter in it.
#[test]
fn a_heading_is_stated_or_inferred_page_by_page() {
    let line = |font: &str, size: u32, y: u32, text: &str| {
        format!("BT /{font} {size} Tf 30 {y} Td ({text}) Tj ET\n")
    };
    let marked = |mcid: u32, kind: &str, line: String| {
        format!("/{kind} << /MCID {mcid} >> BDC\n{line}EMC\n")
    };
    let first = [
        marked(0, "H", line("F1", 10, 360, "Part")),
        marked(1, "H", line("F1", 10, 320, "Chapter")),
        marked(2, "P", line("F1", 24, 280, "No heading, however large")),
        marked(3, "H5", line("F1", 10, 240, " ")),
    ];
    let body = |y: u32| {
        line(
            "F1",
            10,
            y,
            "Text enough that its size is the one of the page.",
        )
    };
    let loose = [
        line("F1", 20, 370, "What comes of the tide?"),
        body(340),
        body(328),
        line("F2", 10, 300, "In bold"),
        body(280),
        line("F1", 14, 250, "Smaller, and yet larger"),
        body(230),
        line("F1", 14, 200, "A large sentence."),
        body(180),
        line("F2", 10, 150, "Bold and a sentence."),
        body(130),
        line("F1", 14, 100, "1"),
        body(80),
    ];
    let last = marked(0, "Title", line("F1", 10, 360, "Annex"));
    let (first, loose) = (first.concat(), loose.concat());
    let bytes = drawn(
        &[(true, &first), (false, &loose), (true, &last)],
        &[
            "<< /Type /StructTreeRoot /K [21 0 R 27 0 R] /RoleMap << /Title /H2 >> \
             /ParentTree << /Nums [0 [22 0 R 24 0 R 25 0 R 26 0 R] 2 [27 0 R]] >> >>",
            "<< /S /Sect /P 20 0 R /K [22 0 R 23 0 R] >>",
            "<< /S /H /P 21 0 R /Pg 5 0 R /K 0 >>",
            "<< /S /Sect /P 21 0 R /K [24 0 R 25 0 R 26 0 R] >>",
            "<< /S /H /P 23 0 R /Pg 5 0 R /K 1 >>",
            "<< /S /P /P 23 0 R /Pg 5 0 R /K 2 >>",
            "<< /S /H5 /P 23 0 R /Pg 5 0 R /K 3 >>",
            "<< /S /Title /P 20 0 R /Pg 9 0 R /K 0 >>",
        ],
    );
    let document = Document::open(bytes).expect("it opens");
    let made = bookmarks::generate(&document, &GenerateOptions::default());
    let said: Vec<_> = made
        .headings
        .iter()
        .map(|one| {
            let Some(Target::Page { index, .. }) = one.target else {
                panic!("{one:?} is on a page");
            };
            (index, one.level, &*one.title, one.source)
        })
        .collect();
    use HeadingSource::{Inferred, Stated};
    let expected = [
        (0, 2, "Part", Stated),
        (0, 3, "Chapter", Stated),
        (1, 1, "What comes of the tide?", Inferred),
        (1, 3, "In bold", Inferred),
        (1, 2, "Smaller, and yet larger", Inferred),
        (2, 2, "Annex", Stated),
    ];
    assert_eq!(said, expected);
    let mut entries = Vec::new();
    read_through(&made.entries, "", &mut entries);
    let entries: Vec<_> = entries
        .iter()
        .map(|(under, title)| (&**under, &**title))
        .collect();
    let expected = [
        ("", "Part"),
        ("Part", "Chapter"),
        ("", "What comes of the tide?"),
        ("What comes of the tide?", "In bold"),
        ("What comes of the tide?", "Smaller, and yet larger"),
        ("What comes of the tide?", "Annex"),
    ];
    assert_eq!(entries, expected);
}

/// What a document's catalog says of the whole of it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Settings {
    language: Option<String>,
    mode: Option<PageMode>,
    arrangement: Option<PageArrangement>,
    marks: MarkInfo,
}

impl Settings {
    fn of(document: &Document) -> Settings {
        Settings {
            language: document.language(),
            mode: document.page_mode(),
            arrangement: document.page_layout(),
            marks: document.mark_info(),
        }
    }

    /// Those of what `editor` edits, before it is saved.
    fn being_edited(editor: &DocumentEditor) -> Settings {
        let view = editor.view().expect("it reads");
        Settings {
            language: settings::language(&*view),
            mode: settings::page_mode(&*view),
            arrangement: settings::page_layout(&*view),
            marks: settings::mark_info(&*view),
        }
    }

    fn set(&self, editor: &mut DocumentEditor) {
        assert!(editor.set_language(self.language.as_deref()));
        assert!(editor.set_page_mode(self.mode));
        assert!(editor.set_page_layout(self.arrangement));
        assert!(editor.set_mark_info(&self.marks));
    }
}

/// The language, the panel, the arrangement of pages and the marks of a document
/// read back as they are set, each value there is, over none and over another, and
/// all are gone once they are set to none (7.7.2, 14.7.1, 14.9.2).
#[test]
fn settings_round_trip() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    let stated = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Lang (de) /PageMode /UseThumbs \
           /PageLayout /TwoColumnRight /MarkInfo 4 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 99 99] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
        b"<< /Marked false /Suspects true /X-Mine (kept) >>".to_vec(),
    ]);
    let had = Settings {
        language: Some("de".to_string()),
        mode: Some(PageMode::UseThumbs),
        arrangement: Some(PageArrangement::TwoColumnRight),
        marks: MarkInfo {
            marked: Some(false),
            user_properties: None,
            suspects: Some(true),
        },
    };
    assert_eq!(Settings::of(&Document::open(&stated[..]).unwrap()), had);

    let languages = [
        None,
        Some(""),
        Some("en"),
        Some("zh-Hant-TW"),
        Some("x-1-a"),
    ];
    let flags = [None, Some(true), Some(false)];
    // Each value of each, with some of the others.
    let all: Vec<Settings> = (0..18)
        .map(|at| Settings {
            language: languages[at % languages.len()].map(str::to_string),
            mode: PageMode::ALL.get(at % 7).copied(),
            arrangement: PageArrangement::ALL.get((at + 3) % 7).copied(),
            marks: MarkInfo {
                marked: flags[at % 3],
                user_properties: flags[at / 3 % 3],
                suspects: flags[(at + at / 3) % 3],
            },
        })
        .chain([Settings::default()])
        .collect();
    let of = |of: fn(&Settings) -> bool| all.iter().any(of);
    for mode in PageMode::ALL {
        assert!(all.iter().any(|settings| settings.mode == Some(mode)));
    }
    for arrangement in PageArrangement::ALL {
        let is_it = |settings: &Settings| settings.arrangement == Some(arrangement);
        assert!(all.iter().any(is_it));
    }
    assert!(of(
        |settings| settings.mode.is_none() && settings.arrangement.is_some()
    ));

    for input in [&builder.finish()[..], &stated[..], FIXTURE] {
        let document = Document::open(input).expect("it opens");
        // Every one after the last in one editor, and by itself in a document.
        let mut one_after_another = document.editor();
        for settings in &all {
            settings.set(&mut one_after_another);
            assert_eq!(&Settings::being_edited(&one_after_another), settings);
            let mut alone = document.editor();
            settings.set(&mut alone);
            for how in MODES {
                for editor in [&one_after_another, &alone] {
                    let bytes = editor.save(&mode(how));
                    let saved = written_support::rewritten("settings", input, &bytes);
                    assert_eq!(&Settings::of(&saved), settings, "{how:?}");
                }
            }
        }
        // What a document says of its marks that is not modelled stays its own.
        let marks = one_after_another.object_at("/Root/MarkInfo/X-Mine");
        assert_eq!(marks.is_ok(), input.len() == stated.len());
    }
}

/// A language that is no language tag is refused, and what the document states
/// stays (14.9.2.2).
#[test]
fn a_language_that_is_none_is_refused() {
    let document = Document::open(FIXTURE).expect("it opens");
    let mut editor = document.editor();
    for language in [
        "english language",
        "en_GB",
        "-en",
        "en-",
        "123",
        "abcdefghi",
    ] {
        assert!(!editor.set_language(Some(language)), "{language}");
    }
    assert!(!editor.is_dirty());
}
