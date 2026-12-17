//! Word boxes and their TSV, bbox HTML and hOCR, held to the published
//! definitions `docs/design/word-boxes.md` transcribes (ROADMAP row FT-24).
//!
//! The pages are built the way `text_logical_order.rs` builds its pages: a
//! face synthesised to cover exactly what they draw (`epub_support::typeface`)
//! and `DocumentBuilder::glyph_run`, which places every glyph, so a
//! right-to-left line drawn in visual order and a line turned by its run's
//! matrix are what the test says they are.
//!
//! Every expectation is computed here from what [`tinker_pdf::Page::text`]
//! reports, never from the writer: a word is the run of a line's characters
//! between spaces — which on these lines is the design's word, each of
//! `TextLine::words` with the punctuation it touches — its box, and a line's,
//! the union of its characters' quads along the line's baseline, carried into
//! the frame by the page's crop box and `/Rotate` with the arithmetic written
//! out below, enclosed, clipped to the page and rounded outward. At 72 and 144 dpi that
//! arithmetic is the transform's to the last bit, since it scales by one or
//! two, so a whole-pixel box agrees exactly or not at all.
//!
//! bbox HTML and hOCR are read back with `tinker_pdf_xml::html::parse` and
//! held, element by element, to the design's transcription of their published
//! definitions; each is read through the XML reader too, since both are
//! XHTML. hOCR's words are held to the same expectation as TSV's, and every
//! box of either format to the one the design derives from the model's quad.

mod epub_support;
mod written_support;

use epub_support::typeface::Face;
use tinker_pdf::{
    Document, LineDirection, Quad, TextLine, WordBlock, WordBox, WordBoxOptions, WordBoxes,
    WordLine, WordPage, WordParagraph, WriteOptions,
};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph};
use tinker_pdf_xml::html::{self, NodeData};
use tinker_pdf_xml::{Doctype, Limits, Source};

/// The TSV header as the published definition writes it: these twelve names,
/// in this order, one tab between each two.
const PUBLISHED_HEADER: [&str; 12] = [
    "level",
    "page_num",
    "block_num",
    "par_num",
    "line_num",
    "word_num",
    "left",
    "top",
    "width",
    "height",
    "conf",
    "text",
];

/// Shin, lamed, vav, final mem: `shalom`, as it is read.
const SHALOM: &str = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";
/// Ayin, vav, lamed, final mem: `olam`, as it is read.
const OLAM: &str = "\u{5E2}\u{5D5}\u{5DC}\u{5DD}";

/// Everything any page here draws.
const COVERS: &str =
    "Tabcdefghijklmnopqrstuvwxyz ().,!0123456789\u{5E9}\u{5DC}\u{5D5}\u{5DD}\u{5E2}";

/// The font size, and so the advance of every glyph: the face's 500 units of
/// a 1000-unit em at twenty points is ten.
const SIZE: f64 = 20.0;
const ADVANCE: f64 = 10.0;

/// The page every fixture draws on, in points.
const PAGE: (f64, f64) = (400.0, 300.0);

/// The rotated page's crop box: offset from the media box on both axes.
const CROP: (f64, f64, f64, f64) = (10.0, 20.0, 390.0, 290.0);

/// One run: `drawn`'s characters laid left to right one advance apart, in
/// the space `matrix` places.
struct Run {
    drawn: String,
    matrix: [f64; 6],
}

/// An upright run whose baseline starts at `(x, y)`.
fn upright_run(drawn: &str, x: f64, y: f64) -> Run {
    Run {
        drawn: drawn.to_owned(),
        matrix: [1.0, 0.0, 0.0, 1.0, x, y],
    }
}

/// The left-to-right page: two lines of words that carry their punctuation,
/// and a third turned thirty degrees.
fn latin_runs() -> Vec<Run> {
    let (sin, cos) = (0.5, 0.75f64.sqrt());
    vec![
        upright_run("The (quick) fox, jumps!", 30.0, 250.0),
        upright_run("over 43.5 dogs.", 30.0, 225.0),
        Run {
            drawn: "turned, words!".to_owned(),
            matrix: [cos, sin, -sin, cos, 60.0, 60.0],
        },
    ]
}

/// The right-to-left page: `shalom olam.` drawn in visual order, the full
/// stop leftmost.
fn hebrew_runs() -> Vec<Run> {
    let logical = format!("{SHALOM} {OLAM}.");
    let visual: String = logical.chars().rev().collect();
    vec![upright_run(&visual, 40.0, 150.0)]
}

/// A document of one page per entry of `pages`, each drawing its runs.
fn document(pages: &[Vec<Run>]) -> Vec<u8> {
    let face = Face::new("Fixture Words", COVERS);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureWords", &program));
    assert!(builder.set_info(b"CreationDate", "D:20260102030405Z"));
    for runs in pages {
        let mut content = Vec::new();
        for run in runs {
            let texts: Vec<String> = run.drawn.chars().map(String::from).collect();
            let glyphs: Vec<PlacedGlyph<'_>> = run
                .drawn
                .chars()
                .zip(texts.iter())
                .enumerate()
                .map(|(i, (ch, text))| PlacedGlyph {
                    glyph: Glyph {
                        id: face
                            .glyph_of(ch)
                            .expect("the face covers what the page draws"),
                        text,
                    },
                    x: i as f64 * ADVANCE,
                    rise: 0.0,
                })
                .collect();
            assert!(builder.glyph_run(&mut content, b"F0", SIZE, run.matrix, &glyphs));
        }
        builder.add_page(PAGE.0, PAGE.1, |page| page.raw(&content));
    }
    built("document", builder)
}

/// Three pages: the left-to-right page, the right-to-left page, and the
/// left-to-right page again under `/Rotate 90` and a crop box.
fn fixture() -> Document {
    let bytes = document(&[latin_runs(), hebrew_runs(), latin_runs()]);
    let built = converted("fixture", Document::open(bytes).expect("the fixture opens"));
    let mut editor = built.editor();
    assert!(editor.rotate_page(2, 90), "the third page turns");
    assert!(
        editor.set_crop_box(2, CROP.0, CROP.1, CROP.2, CROP.3),
        "the third page crops"
    );
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten(
        "the turned and cropped fixture",
        built.cos().bytes(),
        &saved,
    );
    Document::open(saved).expect("the edited fixture opens")
}

// ---- the expectation, from the text model --------------------------------

/// Where a point of user space lands in the frame: the page as displayed —
/// crop box and `/Rotate`, turning clockwise (7.7.3.3) — from its top-left
/// corner with `y` down, at `scale` pixels a point.
fn to_frame(
    (x0, y0, x1, y1): (f64, f64, f64, f64),
    rotation: u16,
    scale: f64,
    (x, y): (f64, f64),
) -> (f64, f64) {
    let (u, v) = match rotation {
        0 => (x - x0, y1 - y),
        90 => (y - y0, x - x0),
        180 => (x1 - x, y - y0),
        270 => (y1 - y, x1 - x),
        other => panic!("no page here turns {other} degrees"),
    };
    (u * scale, v * scale)
}

/// The smallest quad holding `quads` with sides along and across the first
/// one's baseline.
fn union_along_baseline(quads: &[Quad]) -> Quad {
    let first = quads.first().expect("a character");
    let (dx, dy) = (first.lr.0 - first.ll.0, first.lr.1 - first.ll.1);
    let length = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / length, dy / length);
    let (vx, vy) = (-uy, ux);
    let (mut s0, mut s1, mut t0, mut t1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for quad in quads {
        for (x, y) in [quad.ll, quad.lr, quad.ul, quad.ur] {
            let (s, t) = (x * ux + y * uy, x * vx + y * vy);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
    }
    let point = |s: f64, t: f64| (s * ux + t * vx, s * uy + t * vy);
    Quad {
        ll: point(s0, t0),
        lr: point(s1, t0),
        ul: point(s0, t1),
        ur: point(s1, t1),
    }
}

/// `quad`'s TSV box in a frame of `width` by `height`: its corners carried by
/// `carry`, enclosed, clipped to the page and rounded outward, as `left`,
/// `top`, `width`, `height`.
fn tsv_box(quad: &Quad, carry: &dyn Fn((f64, f64)) -> (f64, f64), (w, h): (u32, u32)) -> [u32; 4] {
    let corners = [quad.ul, quad.ur, quad.ll, quad.lr].map(carry);
    let xs = corners.map(|(x, _)| x);
    let ys = corners.map(|(_, y)| y);
    let min = |v: [f64; 4]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: [f64; 4]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (wf, hf) = (f64::from(w), f64::from(h));
    let left = min(xs).clamp(0.0, wf).floor() as u32;
    let top = min(ys).clamp(0.0, hf).floor() as u32;
    let right = max(xs).clamp(0.0, wf).ceil() as u32;
    let bottom = max(ys).clamp(0.0, hf).ceil() as u32;
    [left, top, right - left, bottom - top]
}

/// A line's words, each the run of its characters between spaces, with the
/// union of their quads.
fn words_between_spaces(line: &TextLine) -> Vec<(String, Quad)> {
    let mut words = Vec::new();
    let mut run: Vec<&tinker_pdf::TextChar> = Vec::new();
    for c in line.chars.iter().chain(std::iter::once(&space())) {
        if c.text.chars().all(char::is_whitespace) {
            if !run.is_empty() {
                let text: String = run.iter().map(|c| c.text.as_str()).collect();
                let quads: Vec<Quad> = run.iter().map(|c| c.quad).collect();
                words.push((text, union_along_baseline(&quads)));
                run.clear();
            }
        } else {
            run.push(c);
        }
    }
    words
}

/// A space, to end the last word of a line.
fn space() -> tinker_pdf::TextChar {
    let nowhere = (0.0, 0.0);
    tinker_pdf::TextChar {
        inserted: false,
        text: " ".to_owned(),
        quad: Quad {
            ul: nowhere,
            ur: nowhere,
            ll: nowhere,
            lr: nowhere,
        },
        size: 0.0,
        origin: nowhere,
        mcid: None,
        stream: 0,
        font: None,
        stated: None,
        artifact: false,
        glyph: None,
    }
}

/// The TSV records the published definition gives `document`'s text at
/// `scale` pixels a point, each its twelve fields.
fn expected_records(document: &Document, scale: f64) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let record = |level: u8, numbers: [u64; 5], edges: [u32; 4], text: &str| {
        let mut fields = vec![level.to_string()];
        fields.extend(numbers.iter().map(u64::to_string));
        fields.extend(edges.iter().map(u32::to_string));
        fields.push("-1".to_owned());
        fields.push(text.to_owned());
        fields
    };
    for page in document.pages() {
        let (crop, rotation) = (page.crop_box(), page.rotation());
        let (displayed_w, displayed_h) = page.size();
        let size = (
            (displayed_w * scale).ceil() as u32,
            (displayed_h * scale).ceil() as u32,
        );
        let carry = |point: (f64, f64)| to_frame(crop, rotation, scale, point);
        let p = u64::from(page.index()) + 1;
        records.push(record(1, [p, 0, 0, 0, 0], [0, 0, size.0, size.1], ""));
        for (b, block) in (1u64..).zip(page.text().blocks()) {
            let edges = tsv_box(&block.quad, &carry, size);
            records.push(record(2, [p, b, 0, 0, 0], edges, ""));
            // A born-digital block is one paragraph, its box the block's.
            records.push(record(3, [p, b, 1, 0, 0], edges, ""));
            for (l, line) in (1u64..).zip(&block.lines) {
                // A line's quad is its characters' along its baseline, as a
                // word's is, so a turned line's box is turned with it.
                let quads: Vec<Quad> = line.chars.iter().map(|c| c.quad).collect();
                let edges = tsv_box(&union_along_baseline(&quads), &carry, size);
                records.push(record(4, [p, b, 1, l, 0], edges, ""));
                for (w, (text, quad)) in (1u64..).zip(words_between_spaces(line)) {
                    let edges = tsv_box(&quad, &carry, size);
                    records.push(record(5, [p, b, 1, l, w], edges, &text));
                }
            }
        }
    }
    records
}

// ---- reading TSV back, by the published definition --------------------------

/// The records of `tsv` past its header, each its fields, after holding the
/// whole file to the published definition: the header is the twelve names,
/// every record a line of twelve tab-separated fields, the levels nest page,
/// block, paragraph, line and word, each number counts from 1 within its
/// parent and is 0 at the levels above it, every box is four whole numbers,
/// and only a word's row has text.
fn read_tsv(tsv: &str) -> Vec<Vec<String>> {
    let body = tsv
        .strip_suffix('\n')
        .expect("every record ends in a line feed");
    let mut lines = body.split('\n');
    let header = lines.next().expect("a header");
    assert_eq!(header, PUBLISHED_HEADER.join("\t"), "the published header");

    let mut records = Vec::new();
    // The numbers of the last row of each level, to hold the counting.
    let mut last: [u64; 5] = [0; 5];
    let mut depth = 0usize;
    for line in lines {
        let fields: Vec<String> = line.split('\t').map(str::to_owned).collect();
        assert_eq!(fields.len(), 12, "twelve fields: {line:?}");
        let level: usize = fields[0].parse().expect("a level");
        assert!((1..=5).contains(&level), "a level from 1 to 5: {line:?}");
        assert!(level <= depth + 1, "a level under its parent: {line:?}");
        let numbers: Vec<u64> = fields[1..6]
            .iter()
            .map(|n| n.parse().expect("a number"))
            .collect();
        for (at, number) in numbers.iter().enumerate() {
            if at + 1 > level {
                assert_eq!(*number, 0, "0 at the levels below: {line:?}");
            }
        }
        // The levels above keep their numbers, and this one counts on from
        // its last sibling, or from 1 under a new parent; a page is numbered
        // by its place in its document.
        for at in 0..level - 1 {
            assert_eq!(numbers[at], last[at], "the parent's number: {line:?}");
        }
        let at = level - 1;
        if level == 1 {
            assert!(numbers[0] >= 1, "a page counts from 1: {line:?}");
        } else {
            let follows = if depth >= level { last[at] + 1 } else { 1 };
            assert_eq!(numbers[at], follows, "counted within its parent: {line:?}");
        }
        last[at] = numbers[at];
        for below in last.iter_mut().skip(level) {
            *below = 0;
        }
        depth = level;
        for edge in &fields[6..10] {
            edge.parse::<u32>().expect("a whole number of pixels");
        }
        if level < 5 {
            assert_eq!(fields[10], "-1", "no confidence but a word's: {line:?}");
            assert_eq!(fields[11], "", "no text but a word's: {line:?}");
        }
        records.push(fields);
    }
    records
}

// ---- the tests ---------------------------------------------------------------

/// **TSV is its published column definition**, on a left-to-right page with
/// a turned line, a right-to-left page and a page under `/Rotate 90` and a
/// crop box: the header, twelve fields a record, the levels and their
/// numbering, `-1` and no text on every row but a word's, and every box the
/// one the design derives from the line's characters — in the default frame
/// and at 144 dpi.
#[test]
fn tsv_holds_its_published_column_definition() {
    let document = fixture();
    for resolution in [72.0, 144.0] {
        let boxes = document.word_boxes(&WordBoxOptions::at_dpi(resolution));
        let records = read_tsv(&boxes.tsv());
        let expected = expected_records(&document, resolution / 72.0);
        assert_eq!(records.len(), expected.len(), "at {resolution} dpi");
        for (got, want) in records.iter().zip(&expected) {
            assert_eq!(got, want, "at {resolution} dpi");
        }

        // The words are the design's, punctuation carried, a right-to-left
        // line's in the order it is read.
        let words: Vec<&str> = records
            .iter()
            .filter(|fields| fields[0] == "5" && fields[1] == "1")
            .map(|fields| fields[11].as_str())
            .collect();
        assert_eq!(
            words,
            ["The", "(quick)", "fox,", "jumps!", "over", "43.5", "dogs.", "turned,", "words!"]
        );
        let hebrew: Vec<&str> = records
            .iter()
            .filter(|fields| fields[0] == "5" && fields[1] == "2")
            .map(|fields| fields[11].as_str())
            .collect();
        let olam = format!("{OLAM}.");
        assert_eq!(hebrew, [SHALOM, olam.as_str()]);

        // The model says the same: each page its size in the frame, the
        // right-to-left line read so, every word without a confidence.
        let [latin, rtl, turned] = &boxes.pages[..] else {
            panic!("three pages");
        };
        let at = |points: f64| (points * resolution / 72.0).ceil() as u32;
        assert_eq!((latin.width, latin.height), (at(PAGE.0), at(PAGE.1)));
        assert_eq!(
            (turned.width, turned.height),
            (at(CROP.3 - CROP.1), at(CROP.2 - CROP.0)),
            "a quarter turn swaps the displayed sides"
        );
        let lines: Vec<&WordLine> = rtl
            .blocks
            .iter()
            .flat_map(|b| &b.paragraphs)
            .flat_map(|p| &p.lines)
            .collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].direction, LineDirection::RightToLeft);
        for page in [latin, rtl, turned] {
            assert_eq!(page.resolution, resolution);
            for block in &page.blocks {
                assert_eq!(block.paragraphs.len(), 1, "a paragraph is its block");
                assert_eq!(block.paragraphs[0].quad, block.quad);
                for line in &block.paragraphs[0].lines {
                    assert!(line.words.iter().all(|w| w.confidence.is_none()));
                }
            }
        }
        // The document's one date stands for both.
        assert_eq!(boxes.created.as_deref(), Some("2026-01-02T03:04:05Z"));
        assert_eq!(boxes.modified, boxes.created);
    }
}

/// The model a recogniser fills, with no page at all: two paragraphs in a
/// block, a turned word, a word past the page's edge, confidences clamped,
/// absent and not a number, an image name, and a page with nothing on it.
fn recogniser_model() -> WordBoxes {
    let rect = tinker_pdf_content::word_boxes::upright;
    let word = |text: &str, quad: Quad, confidence: Option<f32>| WordBox {
        text: text.to_owned(),
        quad,
        confidence,
    };
    let line = |quad: Quad, words: Vec<WordBox>| WordLine {
        quad,
        direction: LineDirection::LeftToRight,
        words,
    };
    let turned = Quad {
        ul: (100.0, 150.0),
        ur: (180.0, 110.0),
        ll: (110.0, 170.0),
        lr: (190.0, 130.0),
    };
    WordBoxes {
        pages: vec![
            WordPage {
                index: 0,
                width: 640,
                height: 500,
                resolution: 300.0,
                image: Some("scan-1.png".to_owned()),
                blocks: vec![
                    WordBlock {
                        quad: rect(61.0, 41.0, 574.0, 413.0),
                        paragraphs: vec![
                            WordParagraph {
                                quad: rect(61.0, 41.0, 574.0, 180.0),
                                lines: vec![
                                    line(
                                        rect(65.0, 41.0, 515.0, 71.0),
                                        vec![
                                            word(
                                                "The",
                                                rect(65.0, 41.0, 111.0, 61.0),
                                                Some(96.063_48),
                                            ),
                                            word(
                                                "(quick)",
                                                rect(128.4, 42.2, 217.6, 66.9),
                                                Some(95.965_7),
                                            ),
                                        ],
                                    ),
                                    line(turned, vec![word("turned", turned, None)]),
                                ],
                            },
                            WordParagraph {
                                quad: rect(61.0, 200.0, 640.0, 500.0),
                                lines: vec![line(
                                    rect(61.0, 400.0, 640.0, 500.0),
                                    vec![
                                        word("100%", rect(61.0, 400.0, 120.0, 430.0), Some(150.0)),
                                        word(
                                            "nan",
                                            rect(130.0, 400.0, 160.0, 430.0),
                                            Some(f32::NAN),
                                        ),
                                        word("clipped", rect(600.5, 480.2, 660.0, 520.0), None),
                                    ],
                                )],
                            },
                        ],
                    },
                    WordBlock {
                        quad: rect(-10.0, -10.0, 20.0, 20.0),
                        paragraphs: vec![WordParagraph {
                            quad: rect(0.0, 0.0, 20.0, 20.0),
                            lines: vec![line(
                                rect(0.0, 0.0, 20.0, 20.0),
                                vec![word("edge", rect(0.0, 0.0, 20.0, 20.0), Some(0.0))],
                            )],
                        }],
                    },
                ],
            },
            WordPage {
                index: 4,
                width: 100,
                height: 100,
                resolution: 72.0,
                image: None,
                blocks: Vec::new(),
            },
        ],
        created: None,
        modified: None,
    }
}

/// A model a recogniser fills, with no page at all, writes its TSV: two
/// paragraphs in a block, a turned word enclosed, a word off the page's edge
/// clipped, confidences written to six places, clamped, or `-1` where there
/// is none or it is not a number, and a page with nothing on it one row.
#[test]
fn a_model_filled_without_a_page_writes_tsv() {
    let boxes = recogniser_model();
    let rows = [
        "1 1 0 0 0 0 0 0 640 500 -1 ",
        "2 1 1 0 0 0 61 41 513 372 -1 ",
        "3 1 1 1 0 0 61 41 513 139 -1 ",
        "4 1 1 1 1 0 65 41 450 30 -1 ",
        "5 1 1 1 1 1 65 41 46 20 96.063477 The",
        "5 1 1 1 1 2 128 42 90 25 95.965698 (quick)",
        "4 1 1 1 2 0 100 110 90 60 -1 ",
        "5 1 1 1 2 1 100 110 90 60 -1 turned",
        "3 1 1 2 0 0 61 200 579 300 -1 ",
        "4 1 1 2 1 0 61 400 579 100 -1 ",
        "5 1 1 2 1 1 61 400 59 30 100.000000 100%",
        "5 1 1 2 1 2 130 400 30 30 -1 nan",
        "5 1 1 2 1 3 600 480 40 20 -1 clipped",
        "2 1 2 0 0 0 0 0 20 20 -1 ",
        "3 1 2 1 0 0 0 0 20 20 -1 ",
        "4 1 2 1 1 0 0 0 20 20 -1 ",
        "5 1 2 1 1 1 0 0 20 20 0.000000 edge",
        "1 5 0 0 0 0 0 0 100 100 -1 ",
    ];
    let mut expected = PUBLISHED_HEADER.join("\t");
    expected.push('\n');
    for row in rows {
        // The rows are written with a space between fields for reading here;
        // a row that is not a word's ends in its empty text field.
        expected.push_str(&row.replace(' ', "\t"));
        expected.push('\n');
    }
    let tsv = boxes.tsv();
    assert_eq!(tsv, expected);
    assert_eq!(read_tsv(&tsv).len(), rows.len());
}

/// A word holding a tab, or any character that ends a line, is written with
/// a space in its place, so it stays one field of one record.
#[test]
fn a_word_holding_a_tab_or_line_break_stays_in_its_row() {
    let rect = tinker_pdf_content::word_boxes::upright;
    let breakers = [
        "a\tb",
        "c\nd",
        "e\r\nf",
        "g\u{b}h",
        "i\u{c}j",
        "k\u{85}l",
        "m\u{2028}n",
        "o\u{2029}p",
    ];
    let words = breakers
        .iter()
        .enumerate()
        .map(|(i, text)| WordBox {
            text: (*text).to_owned(),
            quad: rect(i as f64 * 10.0, 0.0, i as f64 * 10.0 + 8.0, 10.0),
            confidence: None,
        })
        .collect();
    let boxes = WordBoxes {
        pages: vec![WordPage {
            index: 0,
            width: 100,
            height: 20,
            resolution: 72.0,
            image: None,
            blocks: vec![WordBlock {
                quad: rect(0.0, 0.0, 80.0, 10.0),
                paragraphs: vec![WordParagraph {
                    quad: rect(0.0, 0.0, 80.0, 10.0),
                    lines: vec![WordLine {
                        quad: rect(0.0, 0.0, 80.0, 10.0),
                        direction: LineDirection::LeftToRight,
                        words,
                    }],
                }],
            }],
        }],
        ..WordBoxes::default()
    };
    let tsv = boxes.tsv();
    // Nothing that ends a line is left but each record's own line feed, and
    // no tab but the eleven between a record's fields.
    for breaker in ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
        assert!(!tsv.contains(breaker), "{breaker:?} is left in the file");
    }
    for line in tsv.split_terminator('\n') {
        assert_eq!(line.matches('\t').count(), 11, "{line:?}");
    }
    let records = read_tsv(&tsv);
    let texts: Vec<&str> = records
        .iter()
        .filter(|fields| fields[0] == "5")
        .map(|fields| fields[11].as_str())
        .collect();
    assert_eq!(
        texts,
        ["a b", "c d", "e  f", "g h", "i j", "k l", "m n", "o p"]
    );
}

// ---- bbox HTML and hOCR ------------------------------------------------------

/// The XHTML 1.0 Transitional prologue both HTML formats open with.
const XHTML_PROLOGUE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \
\"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n";

/// XHTML's namespace, which the `html` element declares.
const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// hOCR's `ocr-system` as the design transcribes it.
const HOCR_SYSTEM: &str = "tinker-pdf word-boxes/1";

/// hOCR's `ocr-capabilities` as the design transcribes it.
const HOCR_CAPABILITIES: [&str; 7] = [
    "ocr_page",
    "ocr_carea",
    "ocr_par",
    "ocr_line",
    "ocrx_word",
    "ocrp_dir",
    "ocrp_wconf",
];

/// The property names hOCR 1.2 defines (2.4), which a property must be one of
/// or begin `x_`.
const HOCR_PROPERTIES: [&str; 21] = [
    "bbox",
    "baseline",
    "cflow",
    "cuts",
    "hardbreak",
    "image",
    "imagemd5",
    "lpageno",
    "nlp",
    "order",
    "poly",
    "ppageno",
    "scan_res",
    "textangle",
    "x_bboxes",
    "x_confs",
    "x_font",
    "x_fsize",
    "x_scanner",
    "x_source",
    "x_wconf",
];

/// `written`, read by the XML reader to its end: both formats are XHTML, so
/// each must be well-formed XML as well as HTML.
#[track_caller]
fn well_formed_xml(written: &str) {
    let source = Source::new(written.as_bytes()).expect("UTF-8 text");
    for event in source.reader_with(&Limits::DEFAULT, Doctype::SkipExternalId) {
        if let Err(error) = event {
            panic!("not well-formed XML: {error}\n{written}");
        }
    }
}

/// `written` parsed as HTML, the whole of it.
#[track_caller]
fn parsed(written: &str) -> html::Document {
    assert!(written.starts_with(XHTML_PROLOGUE), "{written}");
    well_formed_xml(written);
    let document = html::parse(written, &Limits::DEFAULT);
    assert_eq!(document.stopped(), None);
    document
}

/// The element children of node `at`.
fn children(document: &html::Document, at: usize) -> Vec<usize> {
    document.node(at).map_or_else(Vec::new, |node| {
        node.children
            .iter()
            .copied()
            .filter(|&child| document.node(child).is_some_and(|n| n.element().is_some()))
            .collect()
    })
}

/// The element at `at`.
fn element(document: &html::Document, at: usize) -> &html::Element {
    document
        .node(at)
        .and_then(html::Node::element)
        .expect("an element")
}

/// The text of node `at` and everything under it, in order.
fn text_under(document: &html::Document, at: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![at];
    while let Some(next) = stack.pop() {
        let Some(node) = document.node(next) else {
            continue;
        };
        if let NodeData::Text(text) = &node.data {
            out.push_str(text);
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

/// The attributes of the element at `at`, as `name=value` pairs in order.
fn attributes(document: &html::Document, at: usize) -> Vec<(String, String)> {
    element(document, at)
        .attributes
        .iter()
        .map(|a| (a.qualified(), a.value.clone()))
        .collect()
}

/// The `head` and `body` of a format's document, holding the head to the
/// prologue's `title` and `Content-Type`, then `extra` `meta`s.
fn head_and_body(document: &html::Document) -> (usize, usize) {
    let root = document.document_element().expect("an html element");
    assert_eq!(element(document, root).name, "html");
    assert_eq!(
        element(document, root).attribute("xmlns"),
        Some(XHTML_NAMESPACE)
    );
    let [head, body] = children(document, root)[..] else {
        panic!("html holds a head and a body");
    };
    assert_eq!(element(document, head).name, "head");
    assert_eq!(element(document, body).name, "body");
    let head_children = children(document, head);
    let (title, content_type) = (head_children[0], head_children[1]);
    assert_eq!(element(document, title).name, "title");
    assert_eq!(text_under(document, title), "");
    assert_eq!(
        attributes(document, content_type),
        [
            ("http-equiv".to_owned(), "Content-Type".to_owned()),
            ("content".to_owned(), "text/html; charset=UTF-8".to_owned()),
        ]
    );
    (head, body)
}

/// A quad's box as bbox HTML writes it: its enclosing rectangle clipped to a
/// page of `width` by `height`, each edge to six decimals.
fn six_decimal_box(quad: &Quad, (width, height): (u32, u32)) -> [String; 4] {
    let corners = [quad.ul, quad.ur, quad.ll, quad.lr];
    let xs = corners.map(|(x, _)| x);
    let ys = corners.map(|(_, y)| y);
    let min = |v: [f64; 4]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let max = |v: [f64; 4]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (w, h) = (f64::from(width), f64::from(height));
    [
        min(xs).clamp(0.0, w),
        min(ys).clamp(0.0, h),
        max(xs).clamp(0.0, w),
        max(ys).clamp(0.0, h),
    ]
    .map(|edge| format!("{:.6}", edge + 0.0))
}

/// A quad's box as hOCR writes it: enclosed, clipped and rounded outward.
fn whole_pixel_box(quad: &Quad, page: (u32, u32)) -> [u32; 4] {
    let [left, top, width, height] = tsv_box(quad, &|point| point, page);
    [left, top, left + width, top + height]
}

/// A word's text as both formats can carry it: every control character but
/// tab and line feed, and every noncharacter, as U+FFFD.
fn carried(text: &str) -> String {
    text.chars()
        .map(|c| {
            let code = u32::from(c);
            let noncharacter = (0xFDD0..=0xFDEF).contains(&code) || code & 0xFFFE == 0xFFFE;
            if (c.is_control() && c != '\t' && c != '\n') || noncharacter {
                '\u{FFFD}'
            } else {
                c
            }
        })
        .collect()
}

/// Every `(name, value)` attribute pair of the element at `at` but those in
/// `keys`, which must be there, in that order.
#[track_caller]
fn exactly(document: &html::Document, at: usize, keys: &[&str]) -> Vec<String> {
    let found = attributes(document, at);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        keys,
        "the attributes of <{}>",
        element(document, at).name
    );
    found.into_iter().map(|(_, value)| value).collect()
}

/// Holds `boxes.bbox_html()` to the published definition the design
/// transcribes, and returns each page's words in order.
fn held_as_bbox_html(boxes: &WordBoxes) -> Vec<Vec<String>> {
    let written = boxes.bbox_html();
    let document = parsed(&written);
    let (head, body) = head_and_body(&document);
    assert_eq!(children(&document, head).len(), 2, "a title and a meta");
    let pages = children(&document, body);
    assert_eq!(pages.len(), boxes.pages.len());
    let mut words_of = Vec::new();
    for (&page_at, page) in pages.iter().zip(&boxes.pages) {
        let size = (page.width, page.height);
        assert_eq!(element(&document, page_at).name, "page");
        assert_eq!(
            exactly(&document, page_at, &["width", "height"]),
            [
                format!("{:.6}", f64::from(page.width)),
                format!("{:.6}", f64::from(page.height))
            ]
        );
        let corners = ["xmin", "ymin", "xmax", "ymax"];
        let blocks = children(&document, page_at);
        assert_eq!(blocks.len(), page.blocks.len());
        let mut words = Vec::new();
        for (&block_at, block) in blocks.iter().zip(&page.blocks) {
            assert_eq!(element(&document, block_at).name, "block");
            assert_eq!(
                exactly(&document, block_at, &corners),
                six_decimal_box(&block.quad, size)
            );
            // No paragraph level: a block's lines are its paragraphs'.
            let model_lines: Vec<&WordLine> =
                block.paragraphs.iter().flat_map(|p| &p.lines).collect();
            let lines = children(&document, block_at);
            assert_eq!(lines.len(), model_lines.len());
            for (&line_at, line) in lines.iter().zip(model_lines) {
                assert_eq!(element(&document, line_at).name, "line");
                assert_eq!(
                    exactly(&document, line_at, &corners),
                    six_decimal_box(&line.quad, size)
                );
                let word_elements = children(&document, line_at);
                assert_eq!(word_elements.len(), line.words.len());
                for (&word_at, word) in word_elements.iter().zip(&line.words) {
                    assert_eq!(element(&document, word_at).name, "word");
                    assert_eq!(
                        exactly(&document, word_at, &corners),
                        six_decimal_box(&word.quad, size)
                    );
                    assert!(children(&document, word_at).is_empty());
                    let text = text_under(&document, word_at);
                    assert_eq!(text, carried(&word.text));
                    words.push(text);
                }
            }
        }
        words_of.push(words);
    }
    // The published sample writes `xMin` in camel case; the HTML parser
    // lowercases attribute names, so the written form is checked as written.
    for name in ["xMin=\"", "yMin=\"", "xMax=\"", "yMax=\""] {
        let words: usize = boxes
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .map(|b| {
                1 + b
                    .paragraphs
                    .iter()
                    .flat_map(|p| &p.lines)
                    .map(|l| 1 + l.words.len())
                    .sum::<usize>()
            })
            .sum();
        assert_eq!(written.matches(name).count(), words, "{name}");
    }
    words_of
}

/// One hOCR word as read back: its `id`, its `bbox`, its `x_wconf` and its
/// text.
struct HocrWord {
    id: String,
    bbox: [u32; 4],
    confidence: Option<String>,
    text: String,
}

/// An hOCR `title` read by hOCR 1.2's properties grammar (2.4): key-value
/// pairs separated by `;`, each name one the specification defines, each
/// value words or delimited strings.
#[track_caller]
fn properties(title: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in title.split(';') {
        let pair = pair.trim_matches(' ');
        let (name, value) = pair.split_once(' ').expect("a property and its value");
        assert!(HOCR_PROPERTIES.contains(&name), "the property {name}");
        assert!(!value.is_empty(), "{name} has a value");
        if let Some(string) = value.strip_prefix('"') {
            let string = string.strip_suffix('"').expect("a closed delimited string");
            assert!(!string.is_empty());
            assert!(
                string.chars().all(|c| (' '..='~').contains(&c) && c != '"'),
                "a delimited string of printable ASCII: {string:?}"
            );
        } else {
            assert!(
                value.chars().all(|c| ('!'..='~').contains(&c) || c == ' '),
                "{name}'s value is ASCII words: {value:?}"
            );
        }
        out.push((name.to_owned(), value.to_owned()));
    }
    out
}

/// `bbox`'s four whole numbers.
#[track_caller]
fn uints(value: &str) -> [u32; 4] {
    let numbers: Vec<u32> = value
        .split(' ')
        .map(|n| {
            assert!(n.bytes().all(|b| b.is_ascii_digit()), "a uint: {n:?}");
            n.parse().expect("a uint")
        })
        .collect();
    numbers.try_into().expect("four numbers")
}

/// hOCR's float, `*uint fraction`: digits, a point and two digits here.
#[track_caller]
fn two_decimals(value: &str) -> f64 {
    let (whole, fraction) = value.split_once('.').expect("a fraction");
    assert!(whole.bytes().all(|b| b.is_ascii_digit()), "{value}");
    assert_eq!(fraction.len(), 2, "{value}");
    assert!(fraction.bytes().all(|b| b.is_ascii_digit()), "{value}");
    value.parse().expect("a number")
}

/// The class, id and properties of the hOCR element at `at`, its class one
/// of `class` exactly, on the element `name`.
#[track_caller]
fn hocr_element(
    document: &html::Document,
    at: usize,
    name: &str,
    class: &str,
) -> (String, Vec<(String, String)>) {
    let el = element(document, at);
    assert_eq!(el.name, name, "{class} is a {name}");
    assert_eq!(el.attribute("class"), Some(class));
    let id = el.attribute("id").expect("an id").to_owned();
    let title = el.attribute("title").expect("a title");
    (id, properties(title))
}

/// The expected `textangle` of a line, by the design's rule worked out here
/// with the platform's `atan2`: the baseline's angle counter-clockwise as the
/// page is seen, `None` where it rounds to 0 or 360 or the line is vertical.
fn expected_angle(line: &WordLine) -> Option<f64> {
    if line.direction == LineDirection::TopToBottom {
        return None;
    }
    let (dx, dy) = (
        line.quad.lr.0 - line.quad.ll.0,
        line.quad.lr.1 - line.quad.ll.1,
    );
    let degrees = (-dy).atan2(dx).to_degrees().rem_euclid(360.0);
    let hundredths = (degrees * 100.0).round() as u32 % 36_000;
    (hundredths != 0).then_some(degrees)
}

/// Holds `boxes.hocr()` to hOCR 1.2 as the design maps the model, and returns
/// its words, page by page.
fn held_as_hocr(boxes: &WordBoxes) -> Vec<Vec<HocrWord>> {
    let written = boxes.hocr();
    let document = parsed(&written);
    let (head, body) = head_and_body(&document);
    // Exactly one `ocr-system` and one `ocr-capabilities` (6), and the
    // number of pages.
    let metas: Vec<(String, String)> = children(&document, head)[2..]
        .iter()
        .map(|&at| {
            assert_eq!(element(&document, at).name, "meta");
            let found = exactly(&document, at, &["name", "content"]);
            (found[0].clone(), found[1].clone())
        })
        .collect();
    assert_eq!(
        metas,
        [
            ("ocr-system".to_owned(), HOCR_SYSTEM.to_owned()),
            ("ocr-capabilities".to_owned(), HOCR_CAPABILITIES.join(" ")),
            (
                "ocr-number-of-pages".to_owned(),
                boxes.pages.len().to_string()
            ),
        ]
    );
    let pages = children(&document, body);
    assert_eq!(pages.len(), boxes.pages.len());
    let mut words_of = Vec::new();
    for (&page_at, page) in pages.iter().zip(&boxes.pages) {
        let size = (page.width, page.height);
        let p = page.index + 1;
        let (id, props) = hocr_element(&document, page_at, "div", "ocr_page");
        assert_eq!(id, format!("page_{p}"));
        let mut expected = vec![
            (
                "bbox".to_owned(),
                format!("0 0 {} {}", page.width, page.height),
            ),
            ("ppageno".to_owned(), page.index.to_string()),
        ];
        if let Some(image) = page.image.as_deref().filter(|name| !name.is_empty()) {
            let mut encoded = String::new();
            for byte in image.bytes() {
                if (0x20..=0x7E).contains(&byte) && byte != b'"' && byte != b'%' {
                    encoded.push(char::from(byte));
                } else {
                    encoded.push_str(&format!("%{byte:02X}"));
                }
            }
            expected.push(("image".to_owned(), format!("\"{encoded}\"")));
        }
        assert_eq!(props, expected);
        let mut words = Vec::new();
        let blocks = children(&document, page_at);
        assert_eq!(blocks.len(), page.blocks.len());
        for ((&block_at, block), b) in blocks.iter().zip(&page.blocks).zip(1..) {
            let (id, props) = hocr_element(&document, block_at, "div", "ocr_carea");
            assert_eq!(id, format!("block_{p}_{b}"));
            let [bbox] = &props[..] else {
                panic!("an ocr_carea's one property is its bbox: {props:?}");
            };
            assert_eq!(bbox.0, "bbox");
            assert_eq!(uints(&bbox.1), whole_pixel_box(&block.quad, size));
            let paragraphs = children(&document, block_at);
            assert_eq!(paragraphs.len(), block.paragraphs.len());
            for ((&par_at, paragraph), par) in paragraphs.iter().zip(&block.paragraphs).zip(1..) {
                let (id, props) = hocr_element(&document, par_at, "p", "ocr_par");
                assert_eq!(id, format!("par_{p}_{b}_{par}"));
                assert_eq!(props.len(), 1);
                assert_eq!(uints(&props[0].1), whole_pixel_box(&paragraph.quad, size));
                let lines = children(&document, par_at);
                assert_eq!(lines.len(), paragraph.lines.len());
                for ((&line_at, line), l) in lines.iter().zip(&paragraph.lines).zip(1..) {
                    let (id, props) = hocr_element(&document, line_at, "span", "ocr_line");
                    assert_eq!(id, format!("line_{p}_{b}_{par}_{l}"));
                    assert_eq!(props[0].0, "bbox");
                    assert_eq!(uints(&props[0].1), whole_pixel_box(&line.quad, size));
                    match expected_angle(line) {
                        Some(degrees) => {
                            assert_eq!(props.len(), 2, "{props:?}");
                            assert_eq!(props[1].0, "textangle");
                            let written = two_decimals(&props[1].1);
                            assert!(
                                (written - degrees).abs() < 0.006,
                                "textangle {written} for {degrees}"
                            );
                        }
                        None => assert_eq!(props.len(), 1, "{props:?}"),
                    }
                    let dir = element(&document, line_at).attribute("dir");
                    match line.direction {
                        LineDirection::RightToLeft => assert_eq!(dir, Some("rtl")),
                        _ => assert_eq!(dir, None),
                    }
                    let word_elements = children(&document, line_at);
                    assert_eq!(word_elements.len(), line.words.len());
                    for ((&word_at, word), w) in word_elements.iter().zip(&line.words).zip(1..) {
                        let (id, props) = hocr_element(&document, word_at, "span", "ocrx_word");
                        assert_eq!(id, format!("word_{p}_{b}_{par}_{l}_{w}"));
                        assert_eq!(props[0].0, "bbox");
                        let confidence = match &props[1..] {
                            [] => None,
                            [(name, value)] if name == "x_wconf" => {
                                two_decimals(value);
                                Some(value.clone())
                            }
                            other => panic!("a word's properties: {other:?}"),
                        };
                        // Every box the model's, every confidence its own
                        // clamped into 0 to 100, and none that is not a number.
                        let bbox = uints(&props[0].1);
                        assert_eq!(bbox, whole_pixel_box(&word.quad, size));
                        let wanted = word
                            .confidence
                            .map(f64::from)
                            .filter(|c| !c.is_nan())
                            .map(|c| format!("{:.2}", c.clamp(0.0, 100.0)));
                        assert_eq!(confidence, wanted);
                        assert!(children(&document, word_at).is_empty());
                        let text = text_under(&document, word_at);
                        assert_eq!(text, carried(&word.text));
                        words.push(HocrWord {
                            id,
                            bbox,
                            confidence,
                            text,
                        });
                    }
                    // Words one space apart, so the line reads as the page's.
                    let line_words = &words[words.len() - line.words.len()..];
                    let joined: Vec<&str> = line_words.iter().map(|w| w.text.as_str()).collect();
                    assert_eq!(text_under(&document, line_at), joined.join(" "));
                }
            }
        }
        words_of.push(words);
    }
    // Every class written is a capability (6.2), and so is every property and
    // attribute that needs one.
    for class in ["ocr_page", "ocr_carea", "ocr_par", "ocr_line", "ocrx_word"] {
        assert!(HOCR_CAPABILITIES.contains(&class));
    }
    if written.contains(" dir=\"") {
        assert!(HOCR_CAPABILITIES.contains(&"ocrp_dir"));
    }
    if written.contains("x_wconf") {
        assert!(HOCR_CAPABILITIES.contains(&"ocrp_wconf"));
    }
    words_of
}

/// **bbox HTML is its published elements**, on a left-to-right page with a
/// turned line, a right-to-left page drawn in visual order and a page under
/// `/Rotate 90` and a crop box, at 72 and 144 dpi, and on a model filled with
/// no page: an XHTML document of `page`, `block`, `line` and `word` elements,
/// a page's size and every box the model's quad enclosed and clipped to six
/// decimals, no paragraph level, no confidence, and the words the page's.
#[test]
fn bbox_html_holds_its_published_elements() {
    let document = fixture();
    for resolution in [72.0, 144.0] {
        let boxes = document.word_boxes(&WordBoxOptions::at_dpi(resolution));
        let words = held_as_bbox_html(&boxes);
        let expected = expected_records(&document, resolution / 72.0);
        for (p, page_words) in (1u32..).zip(&words) {
            let wanted: Vec<&str> = expected
                .iter()
                .filter(|fields| fields[0] == "5" && fields[1] == p.to_string())
                .map(|fields| fields[11].as_str())
                .collect();
            assert_eq!(page_words, &wanted, "page {p} at {resolution} dpi");
        }
    }
    let boxes = recogniser_model();
    let words = held_as_bbox_html(&boxes);
    assert_eq!(
        words,
        [
            vec!["The", "(quick)", "turned", "100%", "nan", "clipped", "edge"],
            Vec::<&str>::new(),
        ]
    );
    // The turned word is its enclosing rectangle; the word past the page's
    // edge is clipped, and not rounded.
    let written = boxes.bbox_html();
    assert!(written.contains(
        "<word xMin=\"100.000000\" yMin=\"110.000000\" xMax=\"190.000000\" \
         yMax=\"170.000000\">turned</word>"
    ));
    assert!(written.contains(
        "<word xMin=\"600.500000\" yMin=\"480.200000\" xMax=\"640.000000\" \
         yMax=\"500.000000\">clipped</word>"
    ));
    assert!(!written.contains("96.06"), "bbox HTML writes no confidence");
}

/// **hOCR is its published classes and properties**, on the same pages and
/// model: `ocr_page`, `ocr_carea`, `ocr_par`, `ocr_line` and `ocrx_word` on the
/// elements hOCR 1.2 recommends, each `id` the TSV numbering, each `title` by
/// the properties grammar — `bbox` the TSV's box, `ppageno` the page's index,
/// `image` where the model names one, a turned line's `textangle`, a word's
/// `x_wconf` where it has one — `dir="rtl"` on a right-to-left line, the head's
/// metadata exactly once each, and the words the page's.
#[test]
fn hocr_holds_its_published_classes_and_properties() {
    let document = fixture();
    for resolution in [72.0, 144.0] {
        let boxes = document.word_boxes(&WordBoxOptions::at_dpi(resolution));
        let words = held_as_hocr(&boxes);
        let expected = expected_records(&document, resolution / 72.0);
        for (p, page_words) in (1u32..).zip(&words) {
            let wanted: Vec<&Vec<String>> = expected
                .iter()
                .filter(|fields| fields[0] == "5" && fields[1] == p.to_string())
                .collect();
            assert_eq!(page_words.len(), wanted.len(), "page {p}");
            for (word, fields) in page_words.iter().zip(wanted) {
                let edges: Vec<u32> = fields[6..10].iter().map(|n| n.parse().unwrap()).collect();
                assert_eq!(
                    word.bbox,
                    [edges[0], edges[1], edges[0] + edges[2], edges[1] + edges[3]],
                    "{} at {resolution} dpi",
                    word.text
                );
                assert_eq!(word.text, fields[11]);
                assert_eq!(
                    word.id,
                    format!("word_{}", fields[1..6].join("_")),
                    "the TSV numbering"
                );
                assert_eq!(word.confidence, None, "a page states its text");
            }
        }
        // The turned lines carry a textangle, counter-clockwise as the page is
        // seen: the run turned thirty degrees, and on the page turned a
        // quarter clockwise its two upright lines, now running down the page,
        // and that run, thirty degrees less a quarter. The right-to-left line
        // carries its dir.
        let written = boxes.hocr();
        assert_eq!(written.matches("; textangle ").count(), 4);
        assert_eq!(written.matches("; textangle 30.00\"").count(), 1);
        assert_eq!(written.matches("; textangle 270.00\"").count(), 2);
        assert_eq!(written.matches("; textangle 300.00\"").count(), 1);
        assert_eq!(written.matches(" dir=\"rtl\"").count(), 1);
    }
    let boxes = recogniser_model();
    let words = held_as_hocr(&boxes);
    let confidences: Vec<Option<&str>> = words[0].iter().map(|w| w.confidence.as_deref()).collect();
    assert_eq!(
        confidences,
        [
            Some("96.06"),
            Some("95.97"),
            None,
            Some("100.00"),
            None,
            None,
            Some("0.00")
        ]
    );
    let written = boxes.hocr();
    assert!(written.contains("title=\"bbox 0 0 640 500; ppageno 0; image &quot;scan-1.png&quot;\""));
    assert!(written.contains("title=\"bbox 0 0 100 100; ppageno 4\""));
}

/// **A hostile word stays inside its markup**, in both formats: markup,
/// references, quotation marks, control characters and noncharacters in a
/// word, and a hostile image name, leave a document that is well-formed XML
/// and that an HTML parser reads back to the same elements, each word's text
/// its own with what neither format can carry as U+FFFD, and the image name a
/// delimited string inside its property.
#[test]
fn a_hostile_word_stays_inside_its_markup() {
    let rect = tinker_pdf_content::word_boxes::upright;
    let hostile = [
        "</word></span></p><script>alert('x')</script>",
        "\"quoted\" & 'single' &amp; &#x41;",
        "<b>bold</b><!-- comment -->]]>",
        "\u{0}\u{1}\u{8}\u{b}\u{c}\r\u{1f}\u{7f}\u{85}",
        "\u{fdd0}\u{fffe}\u{ffff}\u{1fffe}",
        "tab\there\nline",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{1F600}",
    ];
    let words: Vec<WordBox> = hostile
        .iter()
        .enumerate()
        .map(|(i, text)| WordBox {
            text: (*text).to_owned(),
            quad: rect(i as f64 * 10.0, 0.0, i as f64 * 10.0 + 8.0, 10.0),
            confidence: Some(50.0),
        })
        .collect();
    let boxes = WordBoxes {
        pages: vec![WordPage {
            index: 0,
            width: 100,
            height: 20,
            resolution: 72.0,
            image: Some("scan \"1\" <\u{e9}>&%.png".to_owned()),
            blocks: vec![WordBlock {
                quad: rect(0.0, 0.0, 70.0, 10.0),
                paragraphs: vec![WordParagraph {
                    quad: rect(0.0, 0.0, 70.0, 10.0),
                    lines: vec![WordLine {
                        quad: rect(0.0, 0.0, 70.0, 10.0),
                        direction: LineDirection::RightToLeft,
                        words,
                    }],
                }],
            }],
        }],
        ..WordBoxes::default()
    };
    let expected: Vec<String> = hostile.iter().map(|text| carried(text)).collect();
    assert_eq!(held_as_bbox_html(&boxes), std::slice::from_ref(&expected));
    let hocr: Vec<String> = held_as_hocr(&boxes)
        .into_iter()
        .flatten()
        .map(|word| word.text)
        .collect();
    assert_eq!(hocr, expected);
    let written = boxes.hocr();
    assert!(written.contains("image &quot;scan %221%22 &lt;%C3%A9&gt;&amp;%25.png&quot;"));
    for written in [boxes.bbox_html(), boxes.hocr()] {
        // Nothing a word holds became markup: no element the formats do not
        // write, and no comment or CDATA section.
        let document = parsed(&written);
        for node in document.nodes() {
            if let Some(el) = node.element() {
                assert!(
                    [
                        "html", "head", "title", "meta", "body", "page", "block", "line", "word",
                        "div", "p", "span"
                    ]
                    .contains(&el.name.as_str()),
                    "a <{}> element",
                    el.name
                );
            }
        }
        assert!(!written.contains("<!--") && !written.contains("<![CDATA["));
    }
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}
