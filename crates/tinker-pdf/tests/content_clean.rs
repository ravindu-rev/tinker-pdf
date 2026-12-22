//! ED-04: cleaning the content of a document.
//!
//! That every fingerprint fixture draws after a cleaning what it drew is
//! `determinism.rs`'s, whose fixtures they are.

use proptest::prelude::*;
use tinker_pdf::clean::{self, CleanOptions, CleanReport};
use tinker_pdf::{Document, DocumentEditor, FormXObject, ObjRef, Object, RenderOptions};
use tinker_pdf::{StampPlacement, WriteOptions};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_cos::{CosDocument, Dict, Name, StreamData};

mod render_support;
mod written_support;
use render_support::same_picture;
use written_support::rewritten;

/// A document of `objects`, of which the first is the catalog.
fn file(objects: &[(u32, String)]) -> Vec<u8> {
    let mut file = String::from("%PDF-1.7\n");
    for (num, object) in objects {
        file += &format!("{num} 0 obj\n{object}\nendobj\n");
    }
    file += "trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n";
    file.into_bytes()
}

fn stream(entries: &str, content: &str) -> String {
    let length = content.len();
    format!("<< {entries} /Length {length} >>\nstream\n{content}\nendstream")
}

/// The catalog and the page tree of pages of 99 points, each its entries, as
/// objects 1, 2 and 3 and on.
fn pages(pages: &[&str]) -> Vec<(u32, String)> {
    let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 3 + n)).collect();
    let (count, kids) = (pages.len(), kids.join(" "));
    let tree = format!("<< /Type /Pages /Count {count} /Kids [{kids}] /MediaBox [0 0 99 99] >>");
    let mut objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, tree),
    ];
    for (num, page) in (3..).zip(pages) {
        let page = format!("<< /Type /Page /Parent 2 0 R {page} >>");
        objects.push((num, page));
    }
    objects
}

/// The cleaning that writes content plainly and does nothing else.
const PLAIN: CleanOptions = CleanOptions {
    normalise: true,
    ..CleanOptions::NONE
};

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

fn content(editor: &DocumentEditor, stream: u32) -> String {
    let bytes = editor.stream_bytes(at(stream)).expect("it decodes");
    String::from_utf8(bytes).expect("ASCII")
}

fn renders(document: &Document) -> Vec<tinker_pdf::Bitmap> {
    let pages = 0..document.page_count();
    pages
        .map(|index| {
            let page = document.page(index).expect("a page");
            page.render(&RenderOptions::default())
        })
        .collect()
}

/// **Every stream a page names is cleaned, once, where it is**: its forms, the
/// group of its soft mask, its pattern's cell, its Type 3 font's procedures and
/// its annotations' appearances, at any remove and by whichever page; nothing
/// that is no content is touched; and every page draws what it drew.
#[test]
fn every_stream_a_page_names_is_cleaned() {
    let plain = "0.50 g 1 1 5 5.0 re f";
    let glyph = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
        /FontMatrix [0.001 0 0 0.001 0 0] /Encoding << /Differences [65 /a] >> /FirstChar 65 \
        /LastChar 65 /Widths [1000] /CharProcs << /a 14 0 R >> \
        /Resources << /XObject << /Deep 15 0 R >> >> >>";
    let named = "<< /XObject << /Form 10 0 R /Image 16 0 R >> /Font << /T3 20 0 R >> \
        /ExtGState << /Mask << /SMask << /S /Luminosity /G 11 0 R >> >> \
        /Big << /Font [21 0 R 9] >> >> /Pattern << /Cell 12 0 R /Shade << /PatternType 2 \
        /ExtGState << /SMask << /S /Alpha /G 13 0 R >> >> /Shading << /ShadingType 2 \
        /ColorSpace /DeviceGray /Coords [0 0 9 9] /Function << /FunctionType 2 /N 1 \
        /Domain [0 1] >> >> >> >> >>";
    let first = "/Resources 30 0 R /Contents 9 0 R /Annots [<< /Type /Annot /Subtype /Stamp \
        /Rect [50 50 90 90] /AP << /N << /On 17 0 R /Off 18 0 R >> /D 19 0 R >> /AS /On >>]";
    let drawn = "q /Form Do Q /Pattern cs /Cell scn 20 20 9 9 re f \
        q /Mask gs 40 40 20 20 re f Q BT /T3 20 Tf 60 10 Td (A) Tj ET \
        /Big gs BT 5 60 Td (A) Tj ET q 9 0 0 9 80 5 cm /Image Do Q";
    let mut objects = pages(&[first, "/Resources 30 0 R /Contents 9 0 R"]);
    let boxed = "/Subtype /Form /BBox [0 0 9 9]";
    objects.extend([
        (9, stream("", drawn)),
        (
            10,
            stream(
                &format!("{boxed} /Resources << /XObject << /In 22 0 R /Self 10 0 R >> >>"),
                "0.10 g 0 0 9 9.0 re f /In Do /Self Do",
            ),
        ),
        (
            11,
            stream(
                "/Subtype /Form /BBox [0 0 99 99] /Group << /S /Transparency /CS /DeviceGray >>",
                "0.70 g 0 0 99.0 99 re f",
            ),
        ),
        (
            12,
            stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9 \
                 /Resources << >>",
                plain,
            ),
        ),
        (13, stream(boxed, plain)),
        (14, stream("", "1000 0 d0 0 0 500 500.0 re f /Deep Do")),
        (15, stream("/Subtype /Form /BBox [0 0 999 999]", plain)),
        // Samples that would read as an operator and its operand.
        (
            16,
            stream(
                "/Subtype /Image /Width 4 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray",
                "1.0w",
            ),
        ),
        (17, stream(boxed, plain)),
        (18, stream(boxed, plain)),
        (19, stream(boxed, plain)),
        (20, glyph.to_string()),
        (21, glyph.replace("14 0 R", "23 0 R")),
        (22, stream(boxed, plain)),
        (23, stream("", "1000 0 d0 0 0 700 700.0 re f")),
        (30, named.to_string()),
    ]);
    let input = file(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let report = clean::apply(&mut editor, &PLAIN);
    assert_eq!(report.left, []);
    let mut written: Vec<u32> = report.written.iter().map(|at| at.num).collect();
    assert_eq!(written[0], 9);
    written.sort_unstable();
    let each = [9, 10, 11, 12, 13, 14, 15, 17, 18, 19, 22, 23];
    assert_eq!(written, each, "each once");
    assert_eq!(
        content(&editor, 10),
        "0.1 g\n0 0 9 9 re\nf\n/In Do\n/Self Do\n"
    );
    assert_eq!(
        content(&editor, 14),
        "1000 0 d0\n0 0 500 500 re\nf\n/Deep Do\n"
    );
    assert_eq!(content(&editor, 16), "1.0w");
    assert_eq!(clean::apply(&mut editor, &PLAIN), CleanReport::default());

    let saved = editor.save(&WriteOptions::default());
    let cleaned = rewritten("a cleaned document", &input, saved);
    for (before, after) in renders(&document).into_iter().zip(renders(&cleaned)) {
        assert!(before.data.iter().any(|sample| *sample != 255), "it draws");
        same_picture(before, after, "a cleaned page");
    }

    // One page is cleaned with what it names, and the other draws that too.
    let mut editor = document.editor();
    let report = clean::page(&mut editor, 1, &PLAIN).expect("a page");
    let mut written: Vec<u32> = report.written.iter().map(|at| at.num).collect();
    written.sort_unstable();
    // Its content is the other's as well, and is copied for it.
    assert_eq!(written.last(), Some(&31), "{written:?}");
    assert!(written.starts_with(&[4, 10, 11, 12, 13, 14, 15, 22, 23]));
    assert_eq!(content(&editor, 9), drawn);
    assert_eq!(clean::page(&mut editor, 2, &PLAIN), None);
}

/// A stream several pages draw is written where it is where it comes to the same
/// for all of them. Where it does not — an operator written across it and the
/// one after it is another on each page — one thing it comes to stands where it
/// was, and the others in copies; and where a page has it as it was, all do.
#[test]
fn a_stream_pages_share_is_written_once_where_it_comes_to_the_same() {
    let cleaned = |entries: &[&str], objects: &[(u32, &str)]| {
        let mut all = pages(entries);
        let streams = objects.iter();
        all.extend(streams.map(|(num, content)| (*num, stream("", content))));
        let input = file(&all);
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = document.editor();
        let report = clean::apply(&mut editor, &PLAIN);
        let saved = editor.save(&WriteOptions::default());
        let after = rewritten("pages that share a stream", &input, saved);
        for (before, after) in renders(&document).into_iter().zip(renders(&after)) {
            same_picture(before, after, "a page that shares a stream");
        }
        let written: Vec<u32> = report.written.iter().map(|at| at.num).collect();
        let pages = 0..document.page_count();
        let drawn = pages.map(|index| {
            let parts = editor.page_contents(editor.page_ref(index).expect("a page"));
            let parts = parts
                .iter()
                .map(|part| (part.num, content(&editor, part.num)));
            parts.collect::<Vec<_>>()
        });
        (written, drawn.collect::<Vec<_>>())
    };
    let text = |num: u32, content: &str| (num, content.to_string());

    let (written, drawn) = cleaned(
        &["/Contents [9 0 R 10 0 R]", "/Contents [9 0 R 11 0 R]"],
        &[
            (9, "1.0 0 0 rg"),
            (10, "9 9 9 9 re f"),
            (11, "0 0 9 9 re\nf\n"),
        ],
    );
    assert_eq!(written, [10, 9]);
    assert_eq!(
        drawn[0],
        [text(9, "1 0 0 rg\n"), text(10, "9 9 9 9 re\nf\n")]
    );
    assert_eq!(
        drawn[1],
        [text(9, "1 0 0 rg\n"), text(11, "0 0 9 9 re\nf\n")]
    );

    let (written, drawn) = cleaned(
        &[
            "/Contents [9 0 R 10 0 R]",
            "/Contents [9 0 R 11 0 R]",
            "/Contents 9 0 R",
        ],
        &[
            (9, "1.0 0 0"),
            (10, "rg 9 9 9 9 re f"),
            (11, "0 k 0 0 9 9 re f"),
        ],
    );
    assert_eq!(written, [10, 11, 9, 12, 13, 4, 5]);
    assert_eq!(
        drawn[0],
        [text(9, "1 0 0 rg\n"), text(10, "9 9 9 9 re\nf\n")]
    );
    assert_eq!(
        drawn[1],
        [text(12, "1 0 0 0 k\n"), text(11, "0 0 9 9 re\nf\n")]
    );
    assert_eq!(drawn[2], [text(13, "")]);

    let (written, drawn) = cleaned(
        &[
            "/Contents [9 0 R 10 0 R]",
            "/Contents [11 0 R 9 0 R 10 0 R]",
        ],
        &[(9, "4 w\n"), (10, "0 0 m\n9 9 l\nS\n"), (11, "3")],
    );
    assert_eq!(written, [11, 12, 4]);
    assert_eq!(drawn[0][0], text(9, "4 w\n"));
    assert_eq!(drawn[1][..2], [text(11, "3 4 w\n"), text(12, "")]);
}

/// How many of the operator named are in what the streams `of` say, one after
/// the other.
fn count(editor: &DocumentEditor, of: &[ObjRef], operator: &[u8]) -> usize {
    let mut content = Vec::new();
    for stream in of {
        content.extend(editor.stream_bytes(*stream).expect("it decodes"));
        content.push(b'\n');
    }
    let mut operations = Operations::new(&content);
    std::iter::from_fn(|| Some(operations.next_operation()?.operator == operator))
        .filter(|is| *is)
        .count()
}

/// **`q` and `Q` balance by count** (8.4.2) once a document is cleaned, over a
/// page's streams together and in each stream it names, whatever they leave
/// saved and restore too often; and each page draws what it drew, its
/// annotations among it.
#[test]
fn q_and_q_balance_by_count() {
    let red = "1 0 0 rg 9 9 60 60 re f";
    let blue = "0 0 1 rg 40 40 50 50 re f";
    // Past the sixty-four the interpreter keeps, a `q` saves nothing, and its
    // `Q` restores the one before.
    let deep = |n: usize, op: &str| format!("0.0{} w {op} ", n % 10).repeat(n);
    let deep = format!(
        "{}{red} {}{blue}",
        deep(80, "q 1 0 0 1 1 0 cm"),
        deep(90, "Q")
    );
    let contents: Vec<Vec<String>> = [
        vec![&format!("q {red} Q {blue}")[..]],
        vec![&format!("Q {red} Q Q q {blue} Q Q")],
        vec![&format!("q 0.5 0 0 0.5 0 0 cm {red} q {blue}")],
        // A path and a text object left open, the one clipping and the other too.
        vec![&format!("q {red} 0 0 9 9 re W")],
        vec![&format!("{red} q BT /F 60 Tf 7 Tr 9 9 Td (x) Tj")],
        vec![&format!(
            "{red} q q BT /F 60 Tf 7 Tr 9 9 Td (x) Tj 0 0 5 5 re W*"
        )],
        vec!["q 60 0 0 60 9 9 cm BI /W 2 /H 1 /BPC 8 /CS /G ID \x01\x7f"],
        vec!["q", &format!("{red} Q Q q"), blue, "Q q"],
        vec![&deep],
        vec![
            "/Form Do /Pattern cs /Cell scn 0 0 40 40 re f BT /T3 40 Tf 50 9 Td (A) Tj ET",
            red,
        ],
    ]
    .iter()
    .map(|parts| parts.iter().map(|part| part.to_string()).collect())
    .collect();

    let appearances = "/Annots [\
        << /Type /Annot /Subtype /Stamp /Rect [0 60 30 90] /AP << /N 40 0 R >> >> \
        << /Type /Annot /Subtype /Stamp /Rect [60 0 90 30] /AP << /N 41 0 R >> >>]";
    let mut streams = Vec::new();
    let mut entries = Vec::new();
    for parts in &contents {
        let first = 100 + streams.len() as u32;
        let named: Vec<String> = (first..)
            .zip(parts)
            .map(|(num, _)| format!("{num} 0 R"))
            .collect();
        entries.push(format!(
            "/Resources 30 0 R /Contents [{}] {appearances}",
            named.join(" ")
        ));
        streams.extend(
            (first..)
                .zip(parts)
                .map(|(num, part)| (num, stream("", part))),
        );
    }
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    let mut objects = pages(&entries);
    let boxed = "/Subtype /Form /BBox [0 0 30 30] /Resources 30 0 R";
    let nested = [
        (
            40,
            "Q 1 0 1 rg 0 0 30 30 re f q q BT /F 9 Tf 7 Tr 3 3 Td (x) Tj",
        ),
        (
            41,
            "BT /F 9 Tf 3 3 Td (ab) Tj ET 0 1 1 rg q 9 9 30 30 re f Q Q 0 0 9 9 re f",
        ),
        (
            42,
            "Q q 0 1 0 rg 0 0 30 30 re f Q Q 5 5 9 9 re f q 1 0 0 1 9 9 cm",
        ),
        (43, "q 1 0 0 rg 0 0 5 5 re f Q Q q"),
        (44, "1000 0 d0 Q 0 0 500 900 re f q q"),
    ];
    let cell = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9 \
        /Resources << >>";
    for (num, content) in nested {
        let entries = match num {
            43 => cell,
            44 => "",
            _ => boxed,
        };
        objects.push((num, stream(entries, content)));
    }
    objects.push((
        30,
        "<< /XObject << /Form 42 0 R >> /Pattern << /Cell 43 0 R >> /Font << /T3 << /Type /Font \
         /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] \
         /Encoding << /Differences [65 /a] >> /FirstChar 65 /LastChar 65 /Widths [1000] \
         /CharProcs << /a 44 0 R >> /Resources << >> >> \
         /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>"
            .to_string(),
    ));
    objects.extend(streams);
    let input = file(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let before = renders(&document);

    for options in [
        CleanOptions {
            balance: true,
            ..CleanOptions::NONE
        },
        CleanOptions::default(),
    ] {
        let mut editor = document.editor();
        let page = |editor: &DocumentEditor, index: u32| {
            editor.page_contents(editor.page_ref(index).expect("a page"))
        };
        let each: Vec<Vec<ObjRef>> = (0..document.page_count())
            .map(|index| page(&editor, index))
            .chain(nested.map(|(num, _)| vec![at(num)]))
            .collect();
        let counts = |editor: &DocumentEditor, operator: &[u8]| -> Vec<usize> {
            each.iter().map(|of| count(editor, of, operator)).collect()
        };
        let sum = |counts: Vec<usize>| counts.into_iter().sum::<usize>();
        let (saves, restores) = (counts(&editor, b"q"), counts(&editor, b"Q"));
        assert_ne!(saves, restores);
        let report = clean::apply(&mut editor, &options);
        assert_eq!(counts(&editor, b"q"), counts(&editor, b"Q"));
        assert_eq!(
            sum(counts(&editor, b"q")),
            sum(saves.clone()) + report.wrapped
        );
        assert_eq!(
            sum(restores) + report.restores_added,
            sum(saves) + report.restores_dropped
        );
        assert!(
            report.restores_added > 9 && report.restores_dropped > 9,
            "{report:?}"
        );
        assert_eq!(clean::apply(&mut editor, &options), CleanReport::default());

        let saved = editor.save(&WriteOptions::default());
        let cleaned = rewritten("a balanced document", &input, saved);
        for (index, (before, after)) in before.iter().zip(renders(&cleaned)).enumerate() {
            same_picture(before.clone(), after, &format!("page {index}, balanced"));
        }
    }
}

/// The operators of page `index`, each with its operands, that `of` takes.
fn named(editor: &DocumentEditor, index: u32, of: impl Fn(&[u8]) -> bool) -> Vec<String> {
    let page = editor.page_ref(index).expect("a page");
    let mut content = Vec::new();
    for part in editor.page_contents(page) {
        content.extend(editor.stream_bytes(part).expect("it decodes"));
        content.push(b'\n');
    }
    let mut operations = Operations::new(&content);
    let mut found = Vec::new();
    while let Some(operation) = operations.next_operation() {
        if of(operation.operator) {
            let written = String::from_utf8_lossy(operation.written);
            found.push(written.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    found
}

/// **What a page leaves set is kept from what is put after it, a colour nothing
/// is painted in goes, and marked content stays** (ED-04.4): the pages draw what
/// they drew, the structure tree reads as it did from the same sequences, and
/// what is appended to a page starts from the state a page begins in.
#[test]
fn leaks_and_redundant_colours_go_and_marked_content_stays() {
    // Six of these set a colour nothing is painted in; the page ends in a text
    // object, in two sequences, with half the scale and a clip.
    let leaky = [
        "/P <</MCID 0>> BDC 0 g 1 0 0 rg BT /F 20 Tf 5 70 Td (One) Tj ET EMC 1 0 0 rg",
        "0.5 0 0 0.5 0 0 cm /Artifact BMC 0 0 1 rg 0 0 1 rg 10 10 40 40 re f 0 1 0 rg EMC",
        "0 0 180 180 re W n /P <</MCID 1>> BDC /DeviceRGB cs 1 0 0 sc 0.5 g BT /F 20 Tf 5 80 Td \
         (Two) Tj /Span <</MCID 2 /ActualText (III)>> BDC (Three) Tj",
    ];
    // A form paints in the colour it is drawn under, and sets three for nothing.
    let form = "0 0 9 9 re f 0 g 1 g 9 9 9 9 re f 1 g 0 9 9 9 re f 0 g";
    let tidy = "q 0 1 0 rg /P <</MCID 0>> BDC /Form Do EMC 0 0 1 rg /Form Do Q";
    let parts = "/Contents [10 0 R 11 0 R 12 0 R] /StructParents 0";
    let mut objects = pages(&[
        &format!("/Resources 30 0 R {parts}"),
        "/Resources 30 0 R /Contents 13 0 R /StructParents 1",
    ]);
    objects[0].1 = "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 40 0 R \
        /MarkInfo << /Marked true >> >>"
        .to_string();
    objects.extend((10..).zip(leaky).map(|(num, part)| (num, stream("", part))));
    objects.extend([
        (13, stream("", tidy)),
        (
            20,
            stream("/Subtype /Form /BBox [0 0 99 99] /Resources << >>", form),
        ),
        (
            30,
            "<< /XObject << /Form 20 0 R >> /Font << /F << /Type /Font /Subtype /Type1 \
             /BaseFont /Helvetica >> >> >>"
                .to_string(),
        ),
        (
            40,
            "<< /Type /StructTreeRoot /K [41 0 R 42 0 R 43 0 R] /ParentTree << /Nums \
             [0 [41 0 R 42 0 R 42 0 R] 1 [43 0 R]] >> >>"
                .to_string(),
        ),
        (41, "<< /S /P /P 40 0 R /Pg 3 0 R /K 0 >>".to_string()),
        (42, "<< /S /P /P 40 0 R /Pg 3 0 R /K [2 1] >>".to_string()),
        (43, "<< /S /P /P 40 0 R /Pg 4 0 R /K 0 >>".to_string()),
    ]);
    let input = file(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let structure = |document: &Document| {
        let page = document.page(0).expect("a page");
        format!("{:?}", page.structured_text().expect("a structure tree"))
    };
    let is_colour = |op: &[u8]| matches!(op, b"g" | b"rg" | b"cs" | b"sc");
    let marks = |op: &[u8]| matches!(op, b"BMC" | b"BDC" | b"EMC");

    let only = CleanOptions {
        colours: true,
        isolate: true,
        ..CleanOptions::NONE
    };
    for options in [only, CleanOptions::default()] {
        let mut editor = document.editor();
        let (colours, marked) = (named(&editor, 0, is_colour), named(&editor, 0, marks));
        assert_eq!((colours.len(), marked.len()), (9, 6));
        let report = clean::apply(&mut editor, &options);
        assert_eq!(report.colours_dropped, 6 + 3);
        assert_eq!((report.sequences_ended, report.wrapped), (2, 1));
        assert_eq!(
            named(&editor, 0, is_colour),
            ["1 0 0 rg", "0 0 1 rg", "0.5 g"]
        );
        let ended = [marked, vec!["EMC".to_string(); 2]].concat();
        assert_eq!(named(&editor, 0, marks), ended);
        let form = count(&editor, &[at(20)], b"g");
        assert_eq!((form, named(&editor, 1, is_colour).len()), (1, 2));
        assert_eq!(report.written.contains(&at(13)), options.normalise);
        assert_eq!(clean::apply(&mut editor, &options), CleanReport::default());

        let saved = editor.save(&WriteOptions::default());
        let cleaned = rewritten("a document cleaned of its leaks", &input, saved);
        let before = renders(&document);
        for (index, (before, after)) in before.iter().zip(renders(&cleaned)).enumerate() {
            same_picture(before.clone(), after, &format!("page {index}, cleaned"));
        }
        assert_eq!(structure(&cleaned), structure(&document));

        // What is put after it, and what a stamp puts there, which has nothing
        // to close.
        let square = b"0 0 30 30 re f";
        let appended = |document: &Document, is_stamped: bool| {
            let mut editor = document.editor();
            let page = editor.page_ref(0).expect("a page");
            if is_stamped {
                let form = FormXObject {
                    bbox: [0.0, 0.0, 99.0, 99.0],
                    matrix: None,
                    group: None,
                    content: square,
                };
                let form = editor.add_form(&form, Dict::new()).expect("a form");
                assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
            } else {
                let part = editor.allocate();
                editor.put_stream(
                    part,
                    StreamData {
                        dict: Dict::new(),
                        data: square.to_vec(),
                    },
                );
                let mut parts = editor.page_contents(page);
                parts.push(part);
                let Some(Object::Dict(mut entries)) = editor.get(page) else {
                    panic!("a page");
                };
                let parts = parts.into_iter().map(Object::Ref).collect();
                entries.insert(Name::CONTENTS, Object::Array(parts));
                editor.put(page, Object::Dict(entries));
            }
            let parts = editor.page_contents(page).len();
            let saved = editor.save(&WriteOptions::default());
            let written = rewritten(
                "a page something is put after",
                document.cos().bytes(),
                saved,
            );
            (renders(&written).remove(0), parts)
        };
        let (stamped, bracketed) = appended(&document, true);
        let (over_cleaned, parts) = appended(&cleaned, true);
        assert_eq!((bracketed, parts), (5, 4));
        same_picture(stamped.clone(), over_cleaned, "a stamp over a cleaned page");
        let (after_cleaned, _) = appended(&cleaned, false);
        same_picture(
            stamped.clone(),
            after_cleaned,
            "content after a cleaned page's",
        );
        let (after, _) = appended(&document, false);
        assert_ne!(after.data, stamped.data, "the page leaked");
    }
}

/// A stream that would be too long written plainly is left as it is and named,
/// and the others are cleaned.
#[test]
fn a_stream_too_long_to_write_plainly_is_left() {
    // Written without an exponent, each number is 301 digits.
    let long = "1e300 ".repeat(250_000);
    let mut objects = pages(&["/Contents 9 0 R", "/Contents 10 0 R"]);
    objects.extend([(9, stream("", &long)), (10, stream("", "1.0 w"))]);
    objects[4].1 = stream("", &format!("{long} 400 {}", "m 1e300 ".repeat(250_000)));
    let document = CosDocument::open(file(&objects)).expect("it opens");
    let mut editor = DocumentEditor::new(std::sync::Arc::new(document));
    let report = clean::apply(&mut editor, &PLAIN);
    assert_eq!(report.written, [at(10)]);
    assert_eq!(report.left, [at(3)]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever a page's streams hold and however they part it, cleaned they
    /// read as the operators they did, and again as they are.
    #[test]
    fn any_page_reads_as_it_did(parts in proptest::collection::vec(
        proptest::collection::vec(prop_oneof![
            Just("q"), Just("1.50 "), Just(" /N m"), Just("(a\\)"), Just(")"), Just("<4"),
            Just(">"), Just("["), Just("]"), Just(" BI "), Just(" ID "), Just(" EI "),
            Just("%c\n"), Just("%c"), Just("\n"), Just("{ rg}"), Just("w"), Just(" 7 "),
        ], 0..12),
        1..5,
    )) {
        let parts: Vec<String> = parts.iter().map(|part| part.concat()).collect();
        let named: Vec<String> = (0..parts.len()).map(|n| format!("{} 0 R", 10 + n)).collect();
        let mut objects = pages(&[&format!("/Contents [{}]", named.join(" "))]);
        objects.extend((10..).zip(&parts).map(|(num, part)| (num, stream("", part))));
        let document = CosDocument::open(file(&objects)).expect("it opens");
        let mut editor = DocumentEditor::new(std::sync::Arc::new(document));
        let joined = |editor: &DocumentEditor| -> Vec<u8> {
            let parts = (10..).take(parts.len()).map(at);
            let mut parts = parts.flat_map(|part| editor.stream_bytes(part).zip(Some(b'\n')));
            parts.by_ref().flat_map(|(part, joint)| part.into_iter().chain([joint])).collect()
        };
        let operators = |content: &[u8]| {
            let mut read = Vec::new();
            let mut operations = Operations::whole(content);
            while let Some(operation) = operations.next_operation() {
                let image = operation.inline_image().map(<[u8]>::to_vec);
                let operands = operation.operands.iter().filter(|_| image.is_none());
                if !operation.operator.is_empty() {
                    read.push(format!("{:?} {image:?}", operands.collect::<Vec<_>>()));
                }
            }
            read
        };
        let before = joined(&editor);
        clean::apply(&mut editor, &PLAIN);
        let after = joined(&editor);
        prop_assert_eq!(operators(&after), operators(&before));
        let again = clean::apply(&mut editor, &PLAIN);
        prop_assert_eq!(again, CleanReport::default());
    }
}
