//! A document's outline and its settings as [`DocumentEditor`] and
//! [`DocumentBuilder`] write them and [`Document`] reads them back.

mod written_support;

use tinker_pdf::{
    DestKind, Document, DocumentBuilder, OutlineEntry, OutlineItem, OutlineStyle, Target,
    WriteMode, WriteOptions,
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
