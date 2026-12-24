//! A line of a tagged page's text ends with its table cell
//! (`docs/design/structured-text.md`, "A line ends with its table cell").
//!
//! The pages are written object by object, so that each says exactly where a
//! cell's text stands and which structure element holds it. Every character is
//! half an em wide, five points at the size of ten used here, and two cells'
//! texts stand a quarter of an em apart unless a test says otherwise: near
//! enough to be one line to whoever goes by the glyphs alone, as they are in
//! the same page without its structure tree.

mod guard_support;
mod render_support;

use guard_support::{object, pdf, stream};
use tinker_pdf::{Document, InferredTable, TableOptions, TextOptions};

/// How wide each character is.
const WIDE: f64 = 5.0;

/// How far one cell's text stands from the next one's: a quarter of an em.
const APART: f64 = 2.5;

/// One element of a structure tree: its type, and the place in the list of the
/// element that holds it, or none for one the root does.
type Element = (&'static str, Option<usize>);

/// A one-page document whose page shows `content` and has the structure tree of
/// `elements`, in which `/MCID n` of the page belongs to the element at the place
/// `claims` gives for `n`; `/Zelle` is mapped to `/TD`. Without a tree where
/// `elements` is empty. `/F1` reads as ASCII; `/F2` as the letters of the Hebrew
/// alphabet from alef on for `a` on, and as ASCII for the rest.
fn document(content: &str, elements: &[Element], claims: &[usize]) -> Document {
    const FIRST: usize = 9;
    let at = |place: usize| format!("{} 0 R", FIRST + place);
    let font = |differences: &str| {
        object(&format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 32 /LastChar 126 \
             /Widths [{}] /Encoding << /BaseEncoding /WinAnsiEncoding \
             /Differences [{differences}] >> >>",
            "500 ".repeat(95)
        ))
    };
    let letters: String = (0x5D0..=0x5E9).map(|c| format!("/uni{c:04X} ")).collect();
    let held = |held: Option<usize>| {
        let of = elements
            .iter()
            .enumerate()
            .filter(move |(_, e)| e.1 == held);
        of.map(|(place, _)| at(place) + " ").collect::<String>()
    };
    let tree = match elements {
        [] => "",
        _ => "/StructTreeRoot 7 0 R /MarkInfo << /Marked true >>",
    };
    let parents: String = claims.iter().map(|place| at(*place) + " ").collect();
    let mut objects = vec![
        object(&format!("<< /Type /Catalog /Pages 2 0 R {tree} >>")),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /StructParents 0 >>",
        ),
        stream("", content.as_bytes()),
        font(""),
        font(&format!("97 {letters}")),
        object(&format!(
            "<< /Type /StructTreeRoot /K [{}] /ParentTree 8 0 R /RoleMap << /Zelle /TD >> >>",
            held(None)
        )),
        object(&format!("<< /Nums [0 [{parents}]] >>")),
    ];
    for (place, (kind, holder)) in elements.iter().enumerate() {
        let own = claims
            .iter()
            .enumerate()
            .filter(|(_, claim)| **claim == place);
        let own: String = own.map(|(mcid, _)| format!("{mcid} ")).collect();
        let holder = holder.map_or_else(|| "7 0 R".to_owned(), at);
        objects.push(object(&format!(
            "<< /Type /StructElem /S /{kind} /P {holder} /Pg 3 0 R /K [{}{own}] >>",
            held(Some(place))
        )));
    }
    Document::open(pdf(&objects)).expect("the document opens")
}

/// A text object that shows `text` in `font` from `(x, y)` on.
fn shown(font: &str, (x, y): (f64, f64), text: &str) -> String {
    format!("BT /{font} 10 Tf {x} {y} Td ({text}) Tj ET\n")
}

/// `content` in the marked sequence `mcid`.
fn marked(mcid: usize, content: &str) -> String {
    format!("/Span << /MCID {mcid} >> BDC\n{content}EMC\n")
}

/// `texts` on the baseline `y`, each a quarter of an em on from the one before and in a
/// marked sequence of its own, numbered from `first`.
fn row(first: usize, y: f64, texts: &[&str]) -> String {
    let mut x = 50.0;
    let shown = texts.iter().enumerate().map(|(at, text)| {
        let from = x;
        x += WIDE * text.len() as f64 + APART;
        marked(first + at, &shown("F1", (from, y), text))
    });
    shown.collect()
}

/// The lines of the page `options` reads.
fn lines(document: &Document, options: &TextOptions) -> Vec<String> {
    let page = document.page(0).expect("a page");
    let text = page.text_with(options);
    text.lines().iter().map(|line| line.text.clone()).collect()
}

/// The ways to read a page that make no other lines.
fn ways() -> [TextOptions; 4] {
    let default = TextOptions::default();
    [
        default,
        TextOptions {
            content_order: true,
            ..default
        },
        TextOptions {
            ignore_actual_text: true,
            ..default
        },
        TextOptions {
            content_order: true,
            ignore_actual_text: true,
            ..default
        },
    ]
}

/// **Two cells that stand close together are two lines**, header cells and those a role
/// map makes cells among them, whichever way the page is read; and the same glyphs of a
/// page that says nothing of its cells are one.
#[test]
fn a_line_ends_with_its_table_cell() {
    let content = [
        row(0, 200.0, &["Name", "Size"]),
        row(2, 180.0, &["One", "22", "x"]),
    ]
    .concat();
    let elements = [
        ("Table", None),
        ("TR", Some(0)),
        ("TH", Some(1)),
        ("TH", Some(1)),
        ("TR", Some(0)),
        ("TD", Some(4)),
        ("P", Some(5)),
        ("Zelle", Some(4)),
        ("Span", Some(4)),
    ];
    let tagged = document(&content, &elements, &[2, 3, 6, 7, 8]);
    let untagged = document(&content, &[], &[]);
    for options in ways() {
        assert_eq!(
            lines(&tagged, &options),
            ["Name", "Size", "One", "22", "x"],
            "{options:?}"
        );
        assert_eq!(lines(&untagged, &options), ["NameSize", "One22x"]);
        // A space is put in between the cells of the page that does not tell them
        // apart, and none ends a line of the one that does.
        let spaced = TextOptions {
            insert_spaces: true,
            ..options
        };
        assert_eq!(lines(&tagged, &spaced), lines(&tagged, &options));
        assert_eq!(lines(&untagged, &spaced), ["Name Size", "One 22 x"]);
    }
    let text = |document: &Document| document.page(0).expect("a page").text();
    assert_eq!(text(&tagged).plain_text(), "Name\nSize\nOne\n22\nx\n");
    assert_eq!(text(&tagged).search("eS").len(), 0);
    assert_eq!(text(&untagged).search("eS").len(), 1);
}

/// **A row that one text object draws is as many lines as it has cells**, however far
/// apart they stand: a text object is one line to whoever goes by the glyphs alone.
#[test]
fn the_cells_of_one_text_object_are_lines_of_their_own() {
    let content = "BT /F1 10 Tf 50 200 Td /TD << /MCID 0 >> BDC (One) Tj EMC \
                   100 0 Td /TD << /MCID 1 >> BDC (22) Tj EMC \
                   100 0 Td /TD << /MCID 2 >> BDC (x) Tj EMC ET";
    let elements = [
        ("Table", None),
        ("TR", Some(0)),
        ("TD", Some(1)),
        ("TD", Some(1)),
        ("TD", Some(1)),
    ];
    let tagged = document(content, &elements, &[2, 3, 4]);
    let page = tagged.page(0).expect("a page").text();
    let found: Vec<(&str, (f64, f64))> = page
        .lines()
        .iter()
        .map(|line| (&*line.text, (line.quad.bounds().0, line.quad.bounds().2)))
        .collect();
    assert_eq!(
        found,
        [
            ("One", (50.0, 65.0)),
            ("22", (150.0, 160.0)),
            ("x", (250.0, 255.0))
        ]
    );
    assert_eq!(page.blocks().len(), 1, "a row is of one block");
    let untagged = document(content, &[], &[]);
    assert_eq!(lines(&untagged, &TextOptions::default()), ["One22x"]);
}

/// **What is in no cell is not read on into one, nor what is in one out of it**: a text
/// beside a table, and one in a cell beside the table that it holds. A character in no
/// marked sequence, and one in a sequence no element claims, says nothing of where it is
/// and stays with what is drawn before it.
#[test]
fn a_line_is_read_neither_into_a_cell_nor_out_of_one() {
    let elements = [
        ("Lbl", None),
        ("Table", None),
        ("TR", Some(1)),
        ("TD", Some(2)),
        ("P", Some(3)),
        ("Table", Some(3)),
        ("TR", Some(5)),
        ("TD", Some(6)),
        ("P", None),
    ];
    let content = row(0, 200.0, &["a", "bcd", "ef", "g", "hi"]);
    let nested = document(&content, &elements, &[0, 4, 7, 3, 8]);
    for options in ways() {
        assert_eq!(lines(&nested, &options), ["a", "bcd", "ef", "g", "hi"]);
    }

    let content = [
        marked(0, &shown("F1", (50.0, 200.0), "One")),
        shown("F1", (65.0, 200.0), ","),
        marked(7, &shown("F1", (70.0, 200.0), ";")),
        marked(1, &shown("F1", (75.0, 200.0), "22")),
        shown("F1", (85.0, 200.0), "."),
    ]
    .concat();
    let elements = [
        ("Table", None),
        ("TR", Some(0)),
        ("TD", Some(1)),
        ("TD", Some(1)),
    ];
    let beside = document(&content, &elements, &[2, 3]);
    for options in ways() {
        assert_eq!(lines(&beside, &options), ["One,;", "22."]);
    }
}

/// **The elements of one cell, or of none, end no line**: a line of spans, links and
/// labels is one line inside a cell and outside of one, as it is without a tree.
#[test]
fn the_elements_of_one_cell_or_of_none_share_a_line() {
    let texts = ["1.", "bo", "ld", "link"];
    let inside = [
        ("Table", None),
        ("TR", Some(0)),
        ("TD", Some(1)),
        ("Lbl", Some(2)),
        ("P", Some(2)),
        ("Span", Some(4)),
        ("Link", Some(2)),
    ];
    let outside = [
        ("LI", None),
        ("Lbl", Some(0)),
        ("LBody", Some(0)),
        ("Span", Some(2)),
        ("Link", Some(2)),
    ];
    let content = row(0, 200.0, &texts);
    for (elements, claims) in [(&inside[..], [3, 5, 4, 6]), (&outside[..], [1, 3, 2, 4])] {
        let tagged = document(&content, elements, &claims);
        for options in ways() {
            assert_eq!(lines(&tagged, &options), ["1.boldlink"], "{elements:?}");
        }
    }
}

/// **Two right-to-left cells are read each by itself**, in whichever order they are
/// drawn, where the device has made one line of them and where it has made two that meet:
/// the pieces of a line that a content stream split are put together, and a cell's text is
/// no piece of the next one's.
#[test]
fn right_to_left_cells_are_read_each_by_itself() {
    // As read, `a` for alef, `b` for bet and so on.
    let hebrew = |text: &str| -> String {
        let letter = |c: char| match c {
            'a'..='z' => char::from_u32(0x5D0 + c as u32 - 'a' as u32).expect("a letter"),
            c => c,
        };
        text.chars().map(letter).collect()
    };
    let elements = [
        ("Table", None),
        ("TR", Some(0)),
        ("TD", Some(1)),
        ("TD", Some(1)),
    ];
    // A cell as wide as the device lets the pen go back over, and one that is wider.
    for (first, second) in [("abc", "de."), ("abcdefgh", "(1) klmnop.")] {
        // Drawn from left to right, the second cell at the left of the first.
        let drawn = |text: &str| -> String {
            let escaped = |c: char| match c {
                '(' | ')' => format!("\\{c}"),
                c => c.to_string(),
            };
            text.chars().rev().map(escaped).collect()
        };
        let long = |text: &str| WIDE * text.chars().count() as f64;
        let (right, left) = (
            300.0 - long(first),
            300.0 - long(first) - APART - long(second),
        );
        let cells = [
            marked(0, &shown("F2", (right, 200.0), &drawn(first))),
            marked(1, &shown("F2", (left, 200.0), &drawn(second))),
        ];
        let read = [first, second].map(hebrew);
        let in_order = document(&cells.concat(), &elements, &[2, 3]);
        assert_eq!(lines(&in_order, &TextOptions::default()), read);
        let cells: String = cells.into_iter().rev().collect();
        let turned = document(&cells, &elements, &[2, 3]);
        let [read_first, read_second] = read;
        assert_eq!(
            lines(&turned, &TextOptions::default()),
            [read_second, read_first]
        );
        let untagged = document(&cells, &[], &[]);
        assert_eq!(lines(&untagged, &TextOptions::default()).len(), 1);
    }
}

/// **A page read with its structure hidden is read by its glyphs alone**: the table an
/// inference finds on a tagged page is the one it finds on the page without its tree.
#[test]
fn what_is_inferred_is_told_nothing_of_the_cells() {
    let rows = [["ab", "1"], ["cd", "2"], ["ef", "3"], ["gh", "4"]];
    let content: String = rows
        .iter()
        .enumerate()
        .map(|(at, texts)| row(2 * at, 200.0 - 14.0 * at as f64, texts))
        .collect();
    let mut elements = vec![("Table", None)];
    let mut claims = Vec::new();
    for _ in rows {
        let row = elements.len();
        elements.extend([("TR", Some(0)), ("TD", Some(row)), ("TD", Some(row))]);
        claims.extend([row + 1, row + 2]);
    }
    let tagged = document(&content, &elements, &claims);
    let untagged = document(&content, &[], &[]);
    let inferred = |document: &Document| -> Vec<Vec<String>> {
        let options = TableOptions {
            hide_structure: true,
        };
        let page = document.page(0).expect("a page");
        let of = |table: &InferredTable| table.cells.iter().map(|cell| cell.text.clone()).collect();
        page.inferred_tables(&options)
            .tables
            .iter()
            .map(of)
            .collect()
    };
    assert_eq!(inferred(&tagged), inferred(&untagged));
    let stated = tagged.page(0).expect("a page").stated_tables();
    let stated = stated.iter().flat_map(|table| &table.cells);
    let stated: Vec<&str> = stated.map(|cell| &*cell.text).collect();
    assert_eq!(stated, rows.concat());
}
