//! A document's outline and its settings as [`DocumentEditor`] and
//! [`DocumentBuilder`] write them and [`Document`] reads them back.

mod render_support;
mod written_support;

use render_support::raw_pdf;
use tinker_pdf::bookmarks::{self, OutlineFormat, Unwritten};
use tinker_pdf::{
    DestKind, Destination, Document, DocumentBuilder, OutlineEntry, OutlineItem, OutlineStyle,
    Target, WriteMode, WriteOptions,
};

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
