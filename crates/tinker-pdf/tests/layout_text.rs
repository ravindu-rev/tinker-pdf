//! Layout-preserving plain text (`docs/design/layout-text.md`, ROADMAP row
//! FT-19): `Page::layout_text`.
//!
//! Every page here is built at known places — words in standard-14 Courier,
//! whose advance is 600 thousandths of an em in its built-in metrics, so six
//! points at ten and every column exact arithmetic, and runs in a synthesised
//! face (`epub_support::typeface`) for the right-to-left, wide and combining
//! characters Courier cannot draw — and every expected text is computed here
//! from what the page draws: each character's origin, its baseline, the pitch
//! and the leading, by the design's *Expected text, as a fixture's function*.
//! No pitch or tie used here lands a column on a half, so the rounding is
//! never at stake.

mod epub_support;
mod written_support;

use std::collections::{BTreeMap, BTreeSet};

use epub_support::typeface::Face;
use tinker_pdf::{
    CharBoxes, Document, LayoutMode, LayoutOptions, LayoutText, LayoutWarning, LineEnding,
    MultiByte, PageBreak, SingleByte, TextClip, TextEncoding, TextOptions, TextRect,
};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph};

/// A Courier glyph's advance at ten points.
const COURIER: f64 = 6.0;

/// One word of a Courier page: where its first glyph's origin is, and its
/// text.
#[derive(Clone, Copy, Debug)]
struct Word {
    x: f64,
    y: f64,
    text: &'static str,
}

const fn word(x: f64, y: f64, text: &'static str) -> Word {
    Word { x, y, text }
}

/// `text` as a PDF literal string's body.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        assert!(
            c.is_ascii(),
            "{c:?} is no character a Courier page here draws"
        );
        if matches!(c, '\\' | '(' | ')') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A one-page document of `words` in Courier at ten points, each its own
/// text object, in the order given.
fn courier(label: &str, words: &[Word]) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F0", b"Courier"));
    let mut content = String::new();
    for w in words {
        content.push_str(&format!(
            "BT /F0 10 Tf 1 0 0 1 {} {} Tm ({}) Tj ET\n",
            w.x,
            w.y,
            escape(w.text)
        ));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// One character as a fixture draws it: its origin, the text it stands for
/// and the columns that text takes.
#[derive(Clone, Debug)]
struct Drawn {
    x: f64,
    y: f64,
    text: String,
    width: usize,
}

/// Courier words as the characters they draw, in the order drawn, each one
/// advance on from the last.
fn characters(words: &[Word]) -> Vec<Drawn> {
    let mut out = Vec::new();
    for w in words {
        for (i, c) in w.text.chars().enumerate() {
            out.push(Drawn {
                x: w.x + COURIER * i as f64,
                y: w.y,
                text: c.to_string(),
                width: 1,
            });
        }
    }
    out
}

/// The grid the design states for characters on lines on the x axis: rows
/// from the baselines at `leading` and columns from the origins at `pitch`,
/// row 0 the highest baseline and column 0 the leftmost origin; a row's
/// characters in the order their origins stand, ties in the order drawn,
/// each at its column or at the end of the one before; spaces between, a
/// blank line for each empty row, and a line feed after every row.
fn expected(drawn: &[Drawn], pitch: f64, leading: f64) -> String {
    let x0 = drawn.iter().map(|d| d.x).fold(f64::INFINITY, f64::min);
    let y0 = drawn.iter().map(|d| d.y).fold(f64::NEG_INFINITY, f64::max);
    let mut rows: BTreeMap<u64, Vec<(usize, &Drawn)>> = BTreeMap::new();
    for (order, d) in drawn.iter().enumerate() {
        let row = ((y0 - d.y) / leading).round();
        assert!(row >= 0.0 && row.fract() == 0.0);
        rows.entry(row as u64).or_default().push((order, d));
    }
    let mut out = String::new();
    let mut next = 0u64;
    for (row, mut cells) in rows {
        for _ in next..row {
            out.push('\n');
        }
        cells.sort_by(|(a, da), (b, db)| da.x.total_cmp(&db.x).then(a.cmp(b)));
        let mut end = 0usize;
        for (_, d) in cells {
            let own = ((d.x - x0) / pitch).round();
            assert!(own >= 0.0);
            let column = (own as usize).max(end);
            out.push_str(&" ".repeat(column - end));
            out.push_str(&d.text);
            end = column + d.width;
        }
        out.push('\n');
        next = row + 1;
    }
    out
}

/// Page 0's layout text under `options`, as text, with its warnings.
fn layout(doc: &Document, options: &LayoutOptions) -> (String, Vec<LayoutWarning>) {
    let laid = doc.page(0).expect("a page").layout_text(options);
    let text = String::from_utf8(laid.bytes).expect("layout text is UTF-8");
    (text, laid.warnings)
}

/// Two columns of prose and a table under them, drawn row by row, so that
/// every baseline step inside a block is twelve points. The table's middle
/// column is set right and its header at a fraction of a column; its last
/// column is set right.
fn columns_and_a_table() -> Vec<Word> {
    let left = [
        "The grid keeps",
        "each column of",
        "a page where it",
        "stood on paper.",
    ];
    let right = [
        "A second column",
        "sits beside the",
        "first one, on",
        "the same rows.",
    ];
    let mut words = Vec::new();
    for (i, (l, r)) in left.iter().zip(right).enumerate() {
        let y = 720.0 - 12.0 * i as f64;
        words.push(word(72.0, y, l));
        words.push(word(312.0, y, r));
    }
    let table: [[(f64, &'static str); 3]; 3] = [
        [(72.0, "Item"), (183.7, "Qty"), (252.0, "Price")],
        [(72.0, "Apples"), (186.0, "12"), (258.0, "3.40")],
        [(72.0, "Pears"), (192.0, "7"), (252.0, "12.05")],
    ];
    for (i, row) in table.iter().enumerate() {
        let y = 648.0 - 12.0 * i as f64;
        for (x, text) in row {
            words.push(word(*x, y, text));
        }
    }
    words
}

/// **Columns are reproduced with spaces**: two columns of prose and a table
/// come back each word in the column its origin falls in at Courier's pitch
/// of six points, each line in the row its baseline falls in at the twelve
/// points between them, the margins unwritten and two blank rows between the
/// prose and the table.
#[test]
fn columns_are_reproduced_with_spaces() {
    let words = columns_and_a_table();
    let doc = courier("columns and a table", &words);
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, expected(&characters(&words), COURIER, 12.0));
    assert!(warnings.is_empty(), "{warnings:?}");
    // The table's columns stand one under another.
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 9, "{text}");
    let price = |line: &str| line.rfind(|c: char| !c.is_whitespace());
    assert_eq!(price(lines[7]), price(lines[8]), "{text}");
}

/// **A fixed pitch places columns at that pitch**: the same page at five
/// points a column spreads each word over more columns than it has letters,
/// and a fixed leading places the rows at its own spacing.
#[test]
fn a_fixed_pitch_places_columns_at_that_pitch() {
    let words = columns_and_a_table();
    let doc = courier("columns at a fixed pitch", &words);
    let drawn = characters(&words);
    let fixed = LayoutOptions {
        pitch: Some(5.0),
        ..LayoutOptions::default()
    };
    let (text, warnings) = layout(&doc, &fixed);
    assert_eq!(text, expected(&drawn, 5.0, 12.0));
    assert!(warnings.is_empty(), "{warnings:?}");
    // Six points of advance over five of pitch: a column left empty after
    // every few letters.
    assert!(text.starts_with("The  grid  keep s"), "{text}");
    assert_ne!(text, layout(&doc, &LayoutOptions::default()).0);

    let both = LayoutOptions {
        pitch: Some(5.0),
        leading: Some(7.0),
        ..LayoutOptions::default()
    };
    assert_eq!(layout(&doc, &both).0, expected(&drawn, 5.0, 7.0));

    // A pitch that is no length is computed, as is the default.
    let none = LayoutOptions {
        pitch: Some(f64::NAN),
        leading: Some(-3.0),
        ..LayoutOptions::default()
    };
    assert_eq!(
        layout(&doc, &none).0,
        layout(&doc, &LayoutOptions::default()).0
    );
}

/// **A collision pushes the rest of its row**: a word drawn over the end of
/// another is pushed on a column at a time, ties in the order drawn, and a
/// word further on that the push does not reach stays in its column; the row
/// under them is untouched.
#[test]
fn a_collision_pushes_the_rest_of_its_row() {
    let words = [
        word(72.0, 700.0, "ABCD"),
        word(84.0, 700.0, "EF"),
        word(120.0, 700.0, "GH"),
        word(72.0, 688.0, "IJKL"),
    ];
    let doc = courier("a collision", &words);
    let (text, _) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, expected(&characters(&words), COURIER, 12.0));
    assert_eq!(text, "ABCEDF  GH\nIJKL\n");
}

/// **Raw mode is the order the stream drew**: three lines drawn from the
/// bottom of the page up come back in that order, as `Page::text_with` reads
/// them in content order, where the grid stands them top to bottom.
#[test]
fn raw_mode_is_the_order_the_stream_drew() {
    let words = [
        word(72.0, 676.0, "third"),
        word(72.0, 688.0, "second"),
        word(72.0, 700.0, "first"),
    ];
    let doc = courier("lines drawn bottom to top", &words);
    let raw = LayoutOptions {
        mode: LayoutMode::Raw,
        ..LayoutOptions::default()
    };
    let (text, warnings) = layout(&doc, &raw);
    assert_eq!(text, "third\nsecond\nfirst\n");
    assert!(warnings.is_empty());
    let streamed = doc
        .page(0)
        .expect("a page")
        .text_with(&TextOptions {
            content_order: true,
            ..TextOptions::default()
        })
        .plain_text();
    assert_eq!(text, streamed);
    // And the raw mode reads the stream's order whatever the text options
    // say of it.
    let asked = LayoutOptions {
        mode: LayoutMode::Raw,
        text: TextOptions {
            content_order: false,
            ..TextOptions::default()
        },
        ..LayoutOptions::default()
    };
    assert_eq!(layout(&doc, &asked).0, text);

    let (grid, _) = layout(&doc, &LayoutOptions::default());
    assert_eq!(grid, expected(&characters(&words), COURIER, 12.0));
    assert_eq!(grid, "first\nsecond\nthird\n");
}

/// A page past both caps — a word a million points along its row and a line
/// a million points down the page — costs one space and one blank line, and
/// says so.
#[test]
fn a_page_past_both_caps_is_compressed_and_says_so() {
    let words = [
        word(72.0, 700.0, "near"),
        word(1_000_072.0, 700.0, "far"),
        word(72.0, -999_300.0, "deep"),
    ];
    let doc = courier("a page past both caps", &words);
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, "near far\n\ndeep\n");
    assert_eq!(warnings, vec![LayoutWarning::Compressed { page: 0 }]);
}

/// A page with no text is no bytes, in either mode.
#[test]
fn a_page_with_no_text_is_no_bytes() {
    let doc = courier("a page with no text", &[]);
    for mode in [LayoutMode::Grid, LayoutMode::Raw] {
        let options = LayoutOptions {
            mode,
            ..LayoutOptions::default()
        };
        assert_eq!(layout(&doc, &options), (String::new(), Vec::new()));
    }
}

/// A line turned a half turn is read along its own baseline, as ruling 14
/// reads it: its cells are taken from its right end, in the columns they
/// stand in. Read in content order the grid is the picture.
#[test]
fn a_line_turned_a_half_turn_reads_along_its_own_baseline() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F0", b"Courier"));
    let content = "BT /F0 10 Tf 1 0 0 1 264 520 Tm (World) Tj ET\n\
                   BT /F0 10 Tf -1 0 0 -1 300 500 Tm (Hello) Tj ET\n";
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let doc = written_support::authored("a line turned a half turn", builder.finish());
    let page = doc.page(0).expect("a page");
    let read: Vec<String> = page.text().lines().iter().map(|l| l.text.clone()).collect();
    assert_eq!(read, ["World", "Hello"]);

    // `Hello` drawn leftward from 300: `o` at 276, the third column from
    // `World`'s 264, and two rows of ten points down.
    let options = LayoutOptions {
        leading: Some(10.0),
        ..LayoutOptions::default()
    };
    assert_eq!(layout(&doc, &options).0, "World\n\n  Hello\n");
    let picture = LayoutOptions {
        text: TextOptions {
            content_order: true,
            ..TextOptions::default()
        },
        ..options
    };
    assert_eq!(layout(&doc, &picture).0, "World\n\n  olleH\n");
}

/// One Courier line drawn under a text matrix of its own: its text and the
/// matrix `[a b c d e f]`, whose `(e, f)` is the first glyph's origin and
/// whose `(a, b)` is the unit step along the line's baseline.
#[derive(Clone, Copy, Debug)]
struct Turned {
    matrix: [f64; 6],
    text: &'static str,
}

/// A one-page document of `lines` in Courier at ten points, each its own
/// text object under its own text matrix, in the order given.
fn turned(label: &str, lines: &[Turned]) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F0", b"Courier"));
    let mut content = String::new();
    for line in lines {
        let [a, b, c, d, e, f] = line.matrix;
        content.push_str(&format!(
            "BT /F0 10 Tf {a} {b} {c} {d} {e} {f} Tm ({}) Tj ET\n",
            escape(line.text)
        ));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// `tan 5°`, the design's tolerance: a line leaning less than five degrees
/// from an axis is on it.
const TOLERANCE: f64 = 0.087_488_663_525_924;

/// `cos 2.5°` and `sin 2.5°`: a line turned by half the tolerance.
const HALF_TOLERANCE: (f64, f64) = (0.999_048_221_581_857_8, 0.043_619_387_365_336);

/// Each glyph of `line` as the grid places it, by the design's rules: its
/// origin `(e, f) + 6·i·(a, b)`, Courier's six points along the baseline; on
/// a line on the x axis — or a diagonal one laid out on it, `x_axis` — its
/// column from its own origin and its row from the line's first origin, and
/// on a line on the y axis its row from its own origin and its column from
/// the line's first.
fn placed(line: &Turned, x_axis: bool) -> Vec<Drawn> {
    let [a, b, _, _, e, f] = line.matrix;
    line.text
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let (x, y) = (e + COURIER * i as f64 * a, f + COURIER * i as f64 * b);
            Drawn {
                x: if x_axis { x } else { e },
                y: if x_axis { f } else { y },
                text: c.to_string(),
                width: 1,
            }
        })
        .collect()
}

/// Which axis a line's direction `(dx, dy)` is on, by the design's test
/// with the tangent of five degrees: `Some(true)` for the x axis,
/// `Some(false)` for the y axis, `None` for a diagonal line.
fn on_axis((dx, dy): (f64, f64)) -> Option<bool> {
    if dy.abs() <= TOLERANCE * dx.abs() {
        Some(true)
    } else if dx.abs() <= TOLERANCE * dy.abs() {
        Some(false)
    } else {
        None
    }
}

/// **Diagonal text is dropped when asked**: a page of body text, a
/// watermark at 45 degrees, a vertical line — a line turned a quarter turn,
/// its glyphs climbing the page — and a line turned by half the tolerance
/// lays the watermark out on the axis it leans no nearer to than the other,
/// the x axis, by default, as FT-19.2's grid does; with `drop_diagonal` the
/// watermark is left out, the grid laid over the rest with their own
/// origin, while the vertical line stands down its column and the line
/// turned by half the tolerance, which is on the x axis, stands in its row,
/// either way. Each expected text is computed here from each line's matrix,
/// and the raw mode leaves the watermark out as well.
#[test]
fn diagonal_text_is_dropped_when_asked() {
    let (cos, sin) = HALF_TOLERANCE;
    // `cos 45°`, written for both of the watermark matrix's entries so that
    // its steps along `x` and `y` are the same number.
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let body = [
        Turned {
            matrix: [1.0, 0.0, 0.0, 1.0, 72.0, 700.0],
            text: "Body text at the top,",
        },
        Turned {
            matrix: [1.0, 0.0, 0.0, 1.0, 72.0, 688.0],
            text: "a second line of it",
        },
        Turned {
            matrix: [1.0, 0.0, 0.0, 1.0, 72.0, 676.0],
            text: "and a third line.",
        },
    ];
    let tilted = Turned {
        matrix: [cos, sin, -sin, cos, 72.0, 620.0],
        text: "tilted by half the tolerance",
    };
    let vertical = Turned {
        matrix: [0.0, 1.0, -1.0, 0.0, 540.0, 600.0],
        text: "SPINE",
    };
    // At (60, 60), so that the steps along x and along y are the same sums
    // and the line leans no nearer to one axis than to the other; and left
    // of the body and under it, so that column 0 is its while it is laid
    // out.
    let watermark = Turned {
        matrix: [c, c, -c, c, 60.0, 60.0],
        text: "DRAFT",
    };
    let mut lines = body.to_vec();
    lines.extend([tilted, vertical, watermark]);
    let doc = turned("a watermark and a vertical line", &lines);

    // Each line's axis, from its matrix: the step along its baseline.
    assert_eq!(on_axis((1.0, 0.0)), Some(true), "the body");
    assert_eq!(on_axis((cos, sin)), Some(true), "half the tolerance");
    assert_eq!(on_axis((0.0, 1.0)), Some(false), "the vertical line");
    assert_eq!(on_axis((c, c)), None, "the watermark");

    let mut kept: Vec<Drawn> = Vec::new();
    for line in body.iter().chain([&tilted]) {
        kept.extend(placed(line, true));
    }
    kept.extend(placed(&vertical, false));
    let mut every = kept.clone();
    every.extend(placed(&watermark, true));

    // By default the watermark is laid out along its row: FT-19.2's grid,
    // its first glyph column 0 and its row the 53rd under the body's.
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, expected(&every, COURIER, 12.0));
    assert!(warnings.is_empty(), "{warnings:?}");
    // Its glyphs, under five points apart along the row, pushed side by
    // side from column 0.
    assert!(text.ends_with("\nDRAFT\n"), "{text}");

    // Asked, it is left out, and column 0 is the body's.
    let dropped = LayoutOptions {
        drop_diagonal: true,
        ..LayoutOptions::default()
    };
    let (text, warnings) = layout(&doc, &dropped);
    assert_eq!(text, expected(&kept, COURIER, 12.0));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(text.starts_with("Body text at the top,\n"), "{text}");
    // The vertical line stands in one column, its letters climbing it: `E`
    // highest, and each two of the rest, six points apart, pushed side by
    // side in the one row they round to; and the line turned by half the
    // tolerance reads along its row beside them. Nothing follows.
    let column = ((540.0 - 72.0) / COURIER) as usize;
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows.len(), 9, "{text}");
    assert_eq!(rows[6].get(column..), Some("E"), "{text}");
    assert_eq!(rows[7].get(column..), Some("IN"), "{text}");
    assert_eq!(rows[8].get(column..), Some("SP"), "{text}");
    assert!(
        rows[7].starts_with("tilted by half the tolerance "),
        "{text}"
    );

    // The raw mode leaves it out too, and writes the rest in the stream's
    // order.
    let raw = |drop_diagonal: bool| {
        layout(
            &doc,
            &LayoutOptions {
                mode: LayoutMode::Raw,
                drop_diagonal,
                ..LayoutOptions::default()
            },
        )
        .0
    };
    let stream: Vec<&str> = lines.iter().map(|line| line.text).collect();
    assert_eq!(raw(false), format!("{}\n", stream.join("\n")));
    assert_eq!(
        raw(true),
        format!("{}\n", stream[..stream.len() - 1].join("\n"))
    );
}

/// The centre of a Courier glyph's em box at ten points above its origin:
/// the box runs from 0.2 of the size under the baseline to 0.8 over it.
const EM_BOX_MIDDLE: f64 = (0.8 - 0.2) / 2.0 * 10.0;

/// **A region crop lays out only the region**: a page of two columns of
/// prose cropped to its right column, through the extraction options' clip
/// (`TextClip::Rectangle`), lays out the right column alone, column 0 its
/// left edge and row 0 its first baseline; a rectangle cutting through
/// words and rows keeps exactly the characters whose em boxes' centres it
/// holds, with the grid laid over them; and with neither
/// option the page is FT-19.2's grid. Each expected text is computed here
/// from the characters' origins, and the raw mode writes what is kept of
/// each line.
#[test]
fn a_region_crop_lays_out_only_the_region() {
    let left = [
        "The grid keeps",
        "each column of",
        "a page where it",
        "stood on paper.",
    ];
    let right = [
        "A second column",
        "sits beside the",
        "first one, on",
        "the same rows.",
    ];
    let mut words = Vec::new();
    for (i, (l, r)) in left.iter().zip(right).enumerate() {
        let y = 720.0 - 12.0 * i as f64;
        words.push(word(72.0, y, l));
        words.push(word(312.0, y, r));
    }
    let doc = courier("two columns to crop", &words);
    let drawn = characters(&words);

    // With neither option: the whole page.
    assert_eq!(
        layout(&doc, &LayoutOptions::default()).0,
        expected(&drawn, COURIER, 12.0)
    );

    let cropped = |(x0, y0, x1, y1): (f64, f64, f64, f64)| {
        let inside: Vec<Drawn> = drawn
            .iter()
            .filter(|d| {
                let (cx, cy) = (d.x + COURIER / 2.0, d.y + EM_BOX_MIDDLE);
                x0 <= cx && cx <= x1 && y0 <= cy && cy <= y1
            })
            .cloned()
            .collect();
        let options = LayoutOptions {
            text: TextOptions {
                clip: TextClip::Rectangle(TextRect::new(x0, y0, x1, y1)),
                ..TextOptions::default()
            },
            ..LayoutOptions::default()
        };
        (inside, options)
    };

    // The right column: every one of its characters, and none of the left.
    let (inside, options) = cropped((300.0, 600.0, 560.0, 740.0));
    assert_eq!(inside.len(), right.iter().map(|r| r.len()).sum::<usize>());
    let (text, warnings) = layout(&doc, &options);
    assert_eq!(text, expected(&inside, COURIER, 12.0));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(text, format!("{}\n", right.join("\n")));
    // The raw mode writes the same lines, in the stream's order.
    let raw = LayoutOptions {
        mode: LayoutMode::Raw,
        ..options
    };
    assert_eq!(layout(&doc, &raw).0, format!("{}\n", right.join("\n")));

    // A rectangle through the middle of two rows and of their words: the
    // characters from the fourth to the eleventh of the second and third
    // rows, whose centres it holds, laid out from their own corner.
    let (inside, options) = cropped((330.0, 690.0, 380.0, 712.0));
    assert_eq!(inside.len(), 16, "eight characters of each of two rows");
    let (text, _) = layout(&doc, &options);
    assert_eq!(text, expected(&inside, COURIER, 12.0));
    assert_eq!(text, "s beside\nst one, \n");
}

/// Shin, lamed, vav, final mem: `shalom`, as it is read.
const SHALOM: &str = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";

/// The synthesised face's advance at twenty points: 500 units of a 1000-unit
/// em.
const ADVANCE: f64 = 10.0;

fn reversed(text: &str) -> String {
    text.chars().rev().collect()
}

/// One glyph of a run: the text it stands for and where its origin is along
/// the run from the run's own.
type Placed = (String, f64);

/// `text`'s characters laid left to right, one `advance` apart.
fn spaced(text: &str, advance: f64) -> Vec<Placed> {
    text.chars()
        .enumerate()
        .map(|(i, c)| (c.to_string(), advance * i as f64))
        .collect()
}

/// A one-page document of Courier `words` and of runs in `face` at `size`,
/// each `(x, y, glyphs)` drawn from `(x, y)` in the order given.
fn face_page(
    label: &str,
    face: &Face,
    size: f64,
    runs: &[(f64, f64, Vec<Placed>)],
    words: &[Word],
) -> Document {
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F1", b"Fixture", &program));
    assert!(builder.add_base_font(b"F0", b"Courier"));
    let mut content = Vec::new();
    for w in words {
        content.extend_from_slice(
            format!(
                "BT /F0 10 Tf 1 0 0 1 {} {} Tm ({}) Tj ET\n",
                w.x,
                w.y,
                escape(w.text)
            )
            .as_bytes(),
        );
    }
    for (x, y, placed) in runs {
        let glyphs: Vec<PlacedGlyph<'_>> = placed
            .iter()
            .map(|(text, along)| PlacedGlyph {
                glyph: Glyph {
                    id: text
                        .chars()
                        .next()
                        .and_then(|c| face.glyph_of(c))
                        .expect("the face covers what the page draws"),
                    text,
                },
                x: *along,
                rise: 0.0,
            })
            .collect();
        assert!(builder.glyph_run(
            &mut content,
            b"F1",
            size,
            [1.0, 0.0, 0.0, 1.0, *x, *y],
            &glyphs
        ));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// **A right-to-left line keeps its columns in logical order**: a Hebrew
/// line beside a Latin one, a Hebrew line with a number, and a Hebrew word
/// inside a Latin line each stand in the columns their glyphs are drawn in,
/// and each segment reads in the order `Page::text` reads the line — the
/// order whose UAX #9 drawing is the segment as it stands. Read in content
/// order the grid is the picture, and the raw mode the stream.
#[test]
fn a_right_to_left_line_keeps_its_columns_in_logical_order() {
    let face = Face::new(
        "Fixture Hebrew",
        "\u{5E9}\u{5DC}\u{5D5}\u{5DD} abcdefghijklmnopqrstuvwxyz0123456789",
    );
    let numbered = format!("2026 {}", reversed(SHALOM));
    let inside = format!("see {} now", reversed(SHALOM));
    let runs = [
        (40.0, 700.0, spaced("abc", ADVANCE)),
        (200.0, 700.0, spaced(&reversed(SHALOM), ADVANCE)),
        (200.0, 670.0, spaced(&numbered, ADVANCE)),
        (40.0, 640.0, spaced(&inside, ADVANCE)),
    ];
    let doc = face_page("right-to-left lines", &face, 20.0, &runs, &[]);

    // What `Page::text` reads, ruling 14's logical order.
    let page = doc.page(0).expect("a page");
    let read: Vec<String> = page.text().lines().iter().map(|l| l.text.clone()).collect();
    let as_read = [
        "abc".to_owned(),
        SHALOM.to_owned(),
        format!("{SHALOM} 2026"),
        format!("see {SHALOM} now"),
    ];
    assert_eq!(read, as_read);

    // The pitch is the face's advance, ten points, and the leading the
    // thirty between the baselines: the Hebrew segments start where their
    // leftmost glyph is drawn, at (200 - 40) / 10 = 16.
    let at = |x: f64| " ".repeat(((x - 40.0) / ADVANCE) as usize);
    let grid = format!(
        "abc{}{}\n{}{}\n{}\n",
        " ".repeat(16 - 3),
        as_read[1],
        at(200.0),
        as_read[2],
        as_read[3]
    );
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, grid);
    assert!(warnings.is_empty());

    // In content order, every segment as its cells stand: the picture.
    let picture = LayoutOptions {
        text: TextOptions {
            content_order: true,
            ..TextOptions::default()
        },
        ..LayoutOptions::default()
    };
    let drawn = format!(
        "abc{}{}\n{}{}\n{}\n",
        " ".repeat(13),
        reversed(SHALOM),
        at(200.0),
        numbered,
        inside
    );
    assert_eq!(layout(&doc, &picture).0, drawn);

    // The raw mode is the stream's order, line by line.
    let raw = LayoutOptions {
        mode: LayoutMode::Raw,
        ..LayoutOptions::default()
    };
    let stream = format!("abc\n{}\n{numbered}\n{inside}\n", reversed(SHALOM));
    assert_eq!(layout(&doc, &raw).0, stream);
}

/// The ideographs and kana the wide page draws, which `EastAsianWidth.txt`
/// gives `W`.
const HAN: &str = "\u{4E2D}\u{6587}\u{5B57}\u{65E5}\u{672C}";

/// **Wide characters take two columns**: ideographs an em apart at twelve
/// points, two columns apart at Courier's pitch of six, stand side by side
/// with no space between, and a Courier word under them lines up with the
/// column they start in. The pitch is the median advance, Courier's, since
/// the page draws more Latin than Han.
#[test]
fn wide_characters_take_two_columns() {
    let face = Face::new("Fixture Han", HAN).with_advance(1000);
    let words = [
        word(72.0, 700.0, "Kanji and kana"),
        word(72.0, 676.0, "after"),
        word(108.0, 664.0, "x"),
    ];
    let first: String = HAN.chars().take(3).collect();
    let rest: String = HAN.chars().skip(3).collect();
    let runs = [
        (72.0, 688.0, spaced(&first, 12.0)),
        (108.0, 676.0, spaced(&rest, 12.0)),
    ];
    let doc = face_page("wide characters", &face, 12.0, &runs, &words);

    // In the order the page draws: the Courier words, then the runs.
    let mut drawn = characters(&words);
    for (x, y, placed) in &runs {
        for (text, along) in placed {
            drawn.push(Drawn {
                x: x + along,
                y: *y,
                text: text.clone(),
                width: 2,
            });
        }
    }
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, expected(&drawn, COURIER, 12.0));
    assert!(warnings.is_empty());
    assert_eq!(
        text,
        format!("Kanji and kana\n{first}\nafter {rest}\n      x\n")
    );

    // A box option moves no column: the grid reads the em box whatever the
    // caller asks the characters' boxes to be.
    for boxes in [CharBoxes::FontMetrics, CharBoxes::Outline] {
        let options = LayoutOptions {
            text: TextOptions {
                boxes,
                ..TextOptions::default()
            },
            ..LayoutOptions::default()
        };
        assert_eq!(layout(&doc, &options).0, text, "{boxes:?}");
    }
}

/// A combining mark drawn as a glyph of its own takes no column: it rides on
/// the letter before it, so `café` spelled with a combining acute drawn over
/// its `e` fills the four columns `cafe` does under it.
#[test]
fn a_mark_takes_no_column_and_rides_on_its_letter() {
    let face = Face::new("Fixture Latin", "acef\u{301}");
    let mut accented = spaced("cafe", COURIER);
    accented.push(("\u{301}".to_owned(), 3.0 * COURIER));
    let runs = [
        (72.0, 700.0, accented),
        (72.0, 688.0, spaced("cafe", COURIER)),
    ];
    let doc = face_page("a combining mark", &face, 12.0, &runs, &[]);

    let drawn: Vec<Drawn> = runs
        .iter()
        .flat_map(|(x, y, placed)| {
            placed.iter().map(move |(text, along)| Drawn {
                x: x + along,
                y: *y,
                text: text.clone(),
                width: usize::from(text != "\u{301}"),
            })
        })
        .collect();
    let (text, warnings) = layout(&doc, &LayoutOptions::default());
    assert_eq!(text, expected(&drawn, COURIER, 12.0));
    assert_eq!(text, "cafe\u{301}\ncafe\n");
    assert!(warnings.is_empty());
}

/// A document of one page for each list of `pages`, its words in Courier at
/// ten points as [`courier`] draws them; an empty list is a page with no
/// text.
fn courier_pages(label: &str, pages: &[Vec<Word>]) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F0", b"Courier"));
    for words in pages {
        let mut content = String::new();
        for w in words {
            content.push_str(&format!(
                "BT /F0 10 Tf 1 0 0 1 {} {} Tm ({}) Tj ET\n",
                w.x,
                w.y,
                escape(w.text)
            ));
        }
        builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    }
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// **Line endings and page breaks frame the pages.** A built three-page
/// document — three lines twelve points apart, two columns fourteen points
/// apart, and a page with no text — written in each line-ending style and
/// with each page break gives exactly the bytes assembled here from the
/// pages' own rows, each computed from the page's geometry: every row, a
/// blank one included, ended in the style asked for, and every page followed
/// by its break, the last included, a page with no text writing its break
/// alone. One page writes no break; a range past the last page is cut to it,
/// and one that names no page is no bytes. The raw mode is framed the same
/// way.
#[test]
fn line_endings_and_page_breaks_frame_the_pages() {
    let pages = vec![
        vec![
            word(72.0, 700.0, "The first page,"),
            word(72.0, 688.0, "three lines"),
            word(72.0, 676.0, "of Courier."),
        ],
        vec![
            word(72.0, 700.0, "left one"),
            word(300.0, 700.0, "right one"),
            word(72.0, 686.0, "left two"),
            word(300.0, 686.0, "right two"),
        ],
        Vec::new(),
    ];
    let doc = courier_pages("three pages to frame", &pages);
    assert_eq!(doc.page_count(), 3);
    // Each page's rows, from its own geometry: twelve points between the
    // first page's baselines and fourteen between the second's.
    let rows: Vec<Vec<String>> = pages
        .iter()
        .zip([12.0, 14.0, 12.0])
        .map(|(words, leading)| {
            if words.is_empty() {
                return Vec::new();
            }
            expected(&characters(words), COURIER, leading)
                .lines()
                .map(str::to_string)
                .collect()
        })
        .collect();
    assert_eq!(rows[0], ["The first page,", "three lines", "of Courier."]);
    assert_eq!(rows[1].len(), 2);
    let assemble = |range: std::ops::Range<usize>, eol: &str, page_break: &str| -> String {
        rows[range]
            .iter()
            .map(|page| {
                let mut out: String = page.iter().map(|row| format!("{row}{eol}")).collect();
                out.push_str(page_break);
                out
            })
            .collect()
    };
    for (ending, eol) in [
        (LineEnding::Lf, "\n"),
        (LineEnding::CrLf, "\r\n"),
        (LineEnding::Cr, "\r"),
    ] {
        assert_eq!(ending.as_str(), eol);
        for (page_break, after) in [(PageBreak::FormFeed, "\u{c}"), (PageBreak::None, "")] {
            assert_eq!(page_break.as_str(), after);
            let options = LayoutOptions {
                line_ending: ending,
                page_break,
                ..LayoutOptions::default()
            };
            let text = |range: std::ops::Range<u32>| {
                let laid = doc.layout_text(range, &options);
                assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
                String::from_utf8(laid.bytes).expect("layout text is UTF-8")
            };
            assert_eq!(
                text(0..3),
                assemble(0..3, eol, after),
                "{ending:?} {page_break:?}"
            );
            assert_eq!(text(1..3), assemble(1..3, eol, after));
            assert_eq!(
                text(0..40),
                assemble(0..3, eol, after),
                "cut to the last page"
            );
            assert_eq!(text(2..2), "");
            assert_eq!(text(5..9), "");
            // One page writes its rows and no break.
            let one = doc.page(1).expect("a page").layout_text(&options);
            assert_eq!(
                String::from_utf8(one.bytes).expect("UTF-8"),
                assemble(1..2, eol, "")
            );
            // The raw mode: each line's text, ended the same way.
            let raw = doc.layout_text(
                0..3,
                &LayoutOptions {
                    mode: LayoutMode::Raw,
                    ..options
                },
            );
            let drawn: String = pages
                .iter()
                .map(|words| {
                    let mut out: String =
                        words.iter().map(|w| format!("{}{eol}", w.text)).collect();
                    out.push_str(after);
                    out
                })
                .collect();
            assert_eq!(String::from_utf8(raw.bytes).expect("UTF-8"), drawn);
        }
    }
    // The defaults: a line feed after each row and a form feed after each
    // page.
    assert_eq!(
        String::from_utf8(doc.layout_text(0..3, &LayoutOptions::default()).bytes).expect("UTF-8"),
        assemble(0..3, "\n", "\u{c}")
    );
}

/// `text` in UTF-16 after its byte-order mark, each code unit's bytes in the
/// order `order` gives them: the Unicode Standard's §3.10 encoding scheme,
/// built here.
fn utf16(text: &str, order: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = order(0xFEFF).to_vec();
    for unit in text.encode_utf16() {
        out.extend_from_slice(&order(unit));
    }
    out
}

/// **The layout text is written in each encoding.** A page whose one row
/// holds a Latin letter with an accent, the euro sign, a check mark, a
/// Cyrillic letter and a character past U+FFFF — a glyph of the synthesised
/// face standing for U+1F600 — is written in UTF-8 as the row's own bytes and
/// in UTF-16 little- and big-endian as the bytes built here, the byte-order
/// mark first and the last character a surrogate pair; a document of three
/// pages carries one byte-order mark, at its start. A single-byte encoding
/// writes each character's byte and a `?` for each it lacks that the
/// transliteration tables give no replacement it holds, counted — the e
/// acute in windows-1251 is its `e`, counted as transliterated, and a `?`
/// where the tables are not asked; a multi-byte one writes each character's
/// bytes by the same rules, ISO-2022-JP's shifts in its row and none left open
/// at its end; and a page with no text is no bytes in any encoding. The labels
/// are the Encoding Standard's.
#[test]
fn the_layout_text_is_written_in_each_encoding() {
    let drawn = "caf\u{e9} \u{20AC}5 \u{2713} \u{416} ";
    let face = Face::new("Fixture Encodings", &format!("{drawn}#"));
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F1", b"FixtureEncodings", &program));
    let mut texts: Vec<(char, String)> = drawn.chars().map(|c| (c, c.to_string())).collect();
    texts.push(('#', "\u{1F600}".to_string()));
    let glyphs: Vec<PlacedGlyph<'_>> = texts
        .iter()
        .enumerate()
        .map(|(i, (glyph, text))| PlacedGlyph {
            glyph: Glyph {
                id: face.glyph_of(*glyph).expect("the face covers the page"),
                text,
            },
            x: ADVANCE * i as f64,
            rise: 0.0,
        })
        .collect();
    let mut content = Vec::new();
    assert!(builder.glyph_run(
        &mut content,
        b"F1",
        20.0,
        [1.0, 0.0, 0.0, 1.0, 72.0, 700.0],
        &glyphs
    ));
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    builder.add_page(612.0, 792.0, |_| {});
    let bytes = builder.finish();
    let doc = written_support::authored("a row in every encoding", &bytes);
    let page = doc.page(0).expect("a page");
    // One row: the run's characters an advance apart, each in its own column.
    let row = format!("{drawn}\u{1F600}\n");
    let laid = |encoding: TextEncoding| {
        page.layout_text(&LayoutOptions {
            encoding,
            ..LayoutOptions::default()
        })
    };

    let utf8 = laid(TextEncoding::Utf8);
    assert_eq!(utf8.bytes, row.as_bytes());
    assert_eq!((utf8.unencodable, utf8.warnings.len()), (0, 0));
    assert_eq!(
        utf8,
        page.layout_text(&LayoutOptions::default()),
        "the default"
    );
    let little = laid(TextEncoding::Utf16Le);
    assert_eq!(little.bytes, utf16(&row, u16::to_le_bytes));
    assert_eq!(little.bytes[..2], [0xFF, 0xFE]);
    assert_eq!(
        little.bytes[little.bytes.len() - 6..],
        [0x3D, 0xD8, 0x00, 0xDE, b'\n', 0x00],
        "U+1F600 as a surrogate pair, then the line feed"
    );
    let big = laid(TextEncoding::Utf16Be);
    assert_eq!(big.bytes, utf16(&row, u16::to_be_bytes));
    assert_eq!(big.bytes[..4], [0xFE, 0xFF, 0x00, b'c']);
    assert_eq!((little.unencodable, big.unencodable), (0, 0));

    // A document: one byte-order mark, at its start, the pages' form feeds
    // encoded with the rest; the empty page writes its break alone.
    let document = format!("{row}\u{c}\u{c}");
    for (encoding, order) in [
        (
            TextEncoding::Utf16Le,
            u16::to_le_bytes as fn(u16) -> [u8; 2],
        ),
        (TextEncoding::Utf16Be, u16::to_be_bytes),
    ] {
        let options = LayoutOptions {
            encoding,
            ..LayoutOptions::default()
        };
        assert_eq!(
            doc.layout_text(0..2, &options).bytes,
            utf16(&document, order)
        );
        // A page with no text is no bytes, mark and all.
        assert!(doc
            .page(1)
            .expect("a page")
            .layout_text(&options)
            .bytes
            .is_empty());
        assert!(doc.layout_text(2..2, &options).bytes.is_empty());
        // Several ranges are one text, its mark once at the start.
        assert_eq!(
            doc.layout_text_ranges(&[1..2, 0..1], &options).bytes,
            utf16(&format!("\u{c}{row}\u{c}"), order)
        );
    }
    let in_turn = doc.layout_text_ranges(&[1..2, 0..9], &LayoutOptions::default());
    assert_eq!(in_turn.bytes, format!("\u{c}{row}\u{c}\u{c}").as_bytes());

    // windows-1252, by any of its labels: each character's byte, and a `?`
    // for each it lacks, counted.
    for label in [
        "windows-1252",
        "latin1",
        "ISO-8859-1",
        " us-ascii ",
        "ascii",
    ] {
        assert_eq!(
            TextEncoding::for_label(label),
            Some(TextEncoding::SingleByte(SingleByte::Windows1252)),
            "{label:?}"
        );
    }
    let western = laid(TextEncoding::SingleByte(SingleByte::Windows1252));
    assert_eq!(western.bytes, b"caf\xE9 \x805 ? ? ?\n");
    assert_eq!(
        (western.transliterated, western.unencodable),
        (0, 3),
        "the check mark, the zhe and U+1F600"
    );
    let cyrillic = laid(TextEncoding::SingleByte(SingleByte::Windows1251));
    assert_eq!(cyrillic.bytes, b"cafe \x885 ? \xC6 ?\n");
    assert_eq!(
        (cyrillic.transliterated, cyrillic.unencodable),
        (1, 2),
        "the e acute its letter; the check mark and U+1F600 `?`"
    );
    // Not asked, the tables give nothing.
    let untried = page.layout_text(&LayoutOptions {
        encoding: TextEncoding::SingleByte(SingleByte::Windows1251),
        transliterate: false,
        ..LayoutOptions::default()
    });
    assert_eq!(untried.bytes, b"caf? \x885 ? \xC6 ?\n");
    assert_eq!(
        (untried.transliterated, untried.unencodable),
        (0, 3),
        "the e acute, the check mark and U+1F600"
    );

    // A multi-byte encoding, by any of its labels: each character's bytes as
    // its code chart gives them, the e acute its letter where the encoding
    // lacks it, and a `?` for each it lacks that no table replaces.
    for (label, multi, row, counts) in [
        (
            "gb18030",
            MultiByte::Gb18030,
            &b"caf\xA8\xA6 \xA2\xE35 \x81\x37\xBD\x37 \xA7\xA8 \x94\x39\xFC\x36\n"[..],
            (0, 0),
        ),
        (
            "gb2312",
            MultiByte::Gbk,
            b"caf\xA8\xA6 \x805 ? \xA7\xA8 ?\n",
            (0, 2),
        ),
        (
            "big5-hkscs",
            MultiByte::Big5,
            b"cafe \xA3\xE15 ? \xC7\xFA ?\n",
            (1, 2),
        ),
        (
            "euc-jp",
            MultiByte::EucJp,
            b"cafe ?5 ? \xA7\xA8 ?\n",
            (1, 3),
        ),
        (
            "iso-2022-jp",
            MultiByte::Iso2022Jp,
            b"cafe ?5 ? \x1B$B\x27\x28\x1B(B ?\n",
            (1, 3),
        ),
        (
            "sjis",
            MultiByte::ShiftJis,
            b"cafe ?5 ? \x84\x47 ?\n",
            (1, 3),
        ),
        (
            "ks_c_5601-1987",
            MultiByte::EucKr,
            b"cafe \xA2\xE65 ? \xAC\xA8 ?\n",
            (1, 2),
        ),
    ] {
        let encoding = TextEncoding::MultiByte(multi);
        assert_eq!(TextEncoding::for_label(label), Some(encoding), "{label:?}");
        let written = laid(encoding);
        assert_eq!(written.bytes, row, "{label}");
        assert_eq!(
            (written.transliterated, written.unencodable),
            counts,
            "{label}"
        );
        assert!(written.warnings.is_empty(), "{label}");
        // A document is one text: each page's rows and its form feed, and the
        // empty page's form feed alone.
        let options = LayoutOptions {
            encoding,
            ..LayoutOptions::default()
        };
        assert_eq!(
            doc.layout_text(0..2, &options).bytes,
            [row, b"\x0C\x0C"].concat(),
            "{label}"
        );
        let empty = doc.page(1).expect("a page").layout_text(&options);
        assert_eq!(empty, LayoutText::default(), "{label}");
    }

    // The rest of the labels.
    assert_eq!(TextEncoding::for_label("utf8"), Some(TextEncoding::Utf8));
    assert_eq!(
        TextEncoding::for_label("utf-16"),
        Some(TextEncoding::Utf16Le)
    );
    assert_eq!(
        TextEncoding::for_label("UTF-16BE"),
        Some(TextEncoding::Utf16Be)
    );
    assert_eq!(
        TextEncoding::for_label("koi8-r"),
        Some(TextEncoding::SingleByte(SingleByte::Koi8R))
    );
    for none in ["replacement", "x-user-defined", "no-such-encoding", ""] {
        assert_eq!(TextEncoding::for_label(none), None, "{none:?}");
    }
    assert_eq!(TextEncoding::Utf16Be.name(), "UTF-16BE");
    assert_eq!(
        TextEncoding::SingleByte(SingleByte::Windows1252).name(),
        "windows-1252"
    );
}

/// A vendored file of the tree, read by a test: `path` from the crates
/// directory.
fn vendored(path: &str) -> String {
    let full = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// The code points a multi-byte encoding's encoder in the Encoding Standard
/// has bytes for past ASCII, read here from the vendored indexes: those its
/// index maps — Big5's past the Hong Kong extensions, which its encoder writes
/// none of — and those the encoder names itself; or `None` for gb18030, which
/// has them for every character but U+E5E5.
fn multi_byte_codes(encoding: MultiByte) -> Option<BTreeSet<u32>> {
    let name = match encoding {
        MultiByte::Gb18030 => return None,
        MultiByte::Gbk => "gb18030",
        MultiByte::Big5 => "big5",
        MultiByte::EucKr => "euc-kr",
        _ => "jis0208",
    };
    let first = if encoding == MultiByte::Big5 { 5024 } else { 0 };
    let mut codes: BTreeSet<u32> = index_rows(name)
        .into_iter()
        .filter(|&(pointer, _)| pointer >= first)
        .map(|(_, code)| code)
        .collect();
    if name == "jis0208" {
        codes.extend((0xFF61..=0xFF9F).chain([0xA5, 0x203E, 0x2212]));
    }
    Some(codes)
}

/// What `UnicodeData.txt` says of a code point, read here from the vendored
/// file: field 2, its `General_Category`, and field 5, its decomposition
/// mapping with any `<tag>` dropped.
struct Ucd {
    category: BTreeMap<u32, String>,
    mapping: BTreeMap<u32, Vec<u32>>,
}

impl Ucd {
    fn read() -> Ucd {
        let text = vendored("tinker-pdf-content/data/ucd/UnicodeData.txt");
        let (mut category, mut mapping) = (BTreeMap::new(), BTreeMap::new());
        for line in text.lines() {
            let fields: Vec<&str> = line.split(';').collect();
            let code = u32::from_str_radix(fields[0], 16).expect("a code point");
            category.insert(code, fields[2].to_string());
            let parts: Vec<u32> = fields[5]
                .split_whitespace()
                .filter(|part| !part.starts_with('<'))
                .map(|part| u32::from_str_radix(part, 16).expect("a code point"))
                .collect();
            if !parts.is_empty() {
                mapping.insert(code, parts);
            }
        }
        Ucd { category, mapping }
    }

    /// `c`'s full decomposition: its mapping, each part's own applied in
    /// turn until none applies; `c` itself where it has none.
    fn decomposed(&self, c: u32) -> Vec<u32> {
        match self.mapping.get(&c) {
            Some(parts) => parts
                .iter()
                .flat_map(|&part| self.decomposed(part))
                .collect(),
            None => vec![c],
        }
    }

    /// Whether `c` is a mark, `Mn` or `Me`.
    fn mark(&self, c: u32) -> bool {
        matches!(self.category.get(&c).map(String::as_str), Some("Mn" | "Me"))
    }
}

/// CLDR's `Latin-ASCII` transform, read here from the vendored file: each
/// rule of its one rule set that gives one code point what it writes, with
/// no context. The file writes one rule a line, `source → target ;`, a
/// source escaped with `\` or `\uXXXX`, a target of quoted strings, escaped
/// characters and bare ones, and a comment after `#`; a `::` line names
/// another transform and a source in brackets or with a `{` is a set or a
/// context, none of which gives one code point anything.
fn latin_ascii() -> BTreeMap<char, String> {
    let text = vendored("tinker-pdf-content/data/cldr/Latin-ASCII.xml");
    let body = text
        .split_once("<![CDATA[")
        .and_then(|(_, rest)| rest.split_once("]]>"))
        .map(|(body, _)| body)
        .expect("the rules are a CDATA section");
    // One character of a source or a target, as its escape writes it.
    let escaped = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| -> char {
        match chars.next() {
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                char::from_u32(u32::from_str_radix(&hex, 16).expect("hexadecimal"))
                    .expect("a character")
            }
            Some(c) => c,
            None => panic!("an escape of nothing"),
        }
    };
    let mut rules = BTreeMap::new();
    for line in body.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with("::") {
            continue;
        }
        let (source, target) = line.split_once(" → ").expect("a rule");
        if source.starts_with('[') || source.contains('{') || source.contains('}') {
            continue;
        }
        let mut chars = source.chars().peekable();
        let from = match chars.next() {
            Some('\\') => escaped(&mut chars),
            Some(c) => c,
            None => continue,
        };
        if chars.next().is_some() {
            continue;
        }
        let mut to = String::new();
        let mut chars = target.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                ';' => break,
                '\'' => to.extend(chars.by_ref().take_while(|&q| q != '\'')),
                '\\' => to.push(escaped(&mut chars)),
                c if c.is_whitespace() => {}
                c => to.push(c),
            }
        }
        rules.entry(from).or_insert(to);
    }
    rules
}

/// The rows of one of the Encoding Standard's indexes, read here from the
/// vendored file it publishes: each a pointer and the code point it maps to.
fn index_rows(name: &str) -> Vec<(u32, u32)> {
    let text = vendored(&format!(
        "tinker-pdf-xml/data/encoding-indexes/index-{name}.txt"
    ));
    let mut rows = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let pointer: u32 = fields
            .next()
            .and_then(|p| p.trim().parse().ok())
            .expect("a pointer");
        let code = fields
            .next()
            .and_then(|c| c.trim().strip_prefix("0x"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .expect("a code point");
        rows.push((pointer, code));
    }
    rows
}

/// A single-byte encoding's index — ISO-8859-8-I reads ISO-8859-8's — as each
/// code point it maps with the first pointer that maps to it.
fn single_byte_index(encoding: SingleByte) -> BTreeMap<u32, u32> {
    let name = match encoding.name() {
        "ISO-8859-8-I" => "ISO-8859-8",
        other => other,
    };
    let mut first = BTreeMap::new();
    for (pointer, code) in index_rows(&name.to_ascii_lowercase()) {
        first.entry(code).or_insert(pointer);
    }
    first
}

/// Whether an encoding holds a code point.
type Holds = Box<dyn Fn(u32) -> bool>;

/// The bytes an encoding writes of a text whose every character it holds.
type Bytes = Box<dyn Fn(&str) -> Vec<u8>>;

/// An encoding and what it holds and writes, by the published tables as this
/// test reads them.
struct Encoder {
    encoding: TextEncoding,
    holds: Holds,
    bytes: Bytes,
}

/// The twenty-eight single-byte encodings, each character its index's byte,
/// and the seven multi-byte ones, written by their own encoder, which
/// `tinker-pdf-xml`'s `encode_indexes.rs` holds to the published indexes.
fn encoders() -> Vec<Encoder> {
    let single = SingleByte::ALL.into_iter().map(|encoding| {
        let index = std::rc::Rc::new(single_byte_index(encoding));
        let byte = move |c: u32| -> Option<u8> {
            if c < 0x80 {
                u8::try_from(c).ok()
            } else {
                index.get(&c).and_then(|p| u8::try_from(p + 0x80).ok())
            }
        };
        let of = byte.clone();
        Encoder {
            encoding: TextEncoding::SingleByte(encoding),
            holds: Box::new(move |c| byte(c).is_some()),
            bytes: Box::new(move |text| {
                text.chars()
                    .map(|c| of(u32::from(c)).expect("the encoding holds it"))
                    .collect()
            }),
        }
    });
    let multi = MultiByte::ALL.into_iter().map(|encoding| {
        let codes = multi_byte_codes(encoding);
        Encoder {
            encoding: TextEncoding::MultiByte(encoding),
            holds: Box::new(move |c| {
                c < 0x80
                    || match &codes {
                        Some(codes) => codes.contains(&c),
                        None => c != 0xE5E5,
                    }
            }),
            bytes: Box::new(move |text| {
                let (bytes, lacked) = encoding.encode(text);
                assert_eq!(lacked, 0, "{}: {text:?}", encoding.name());
                bytes
            }),
        }
    });
    single.chain(multi).collect()
}

/// The characters of the transliterated page's one row, in the order drawn:
/// a letter every encoding holds; characters the UCD decomposes — an accented
/// letter, a ligature, a superscript, an ellipsis, a compatibility digraph, a
/// fraction, a trademark, a no-break space, OHM SIGN and ANGSTROM SIGN;
/// characters `Latin-ASCII` gives a rule — letters with strokes, a sharp s,
/// ligatures, a dotless i, quotation marks, dashes, guillemets and the
/// copyright sign; and characters neither gives anything — a check mark, a
/// Cyrillic letter, the euro sign, a bullet and a combining acute alone.
const TRANSLITERATED: &str = "a\u{E9}\u{151}\u{FB01}\u{B2}\u{2026}\u{1C4}\u{BD}\u{2122}\u{A0}\
                              \u{2126}\u{212B}\u{141}\u{F8}\u{DF}\u{C6}\u{153}\u{111}\u{131}\
                              \u{2018}\u{2019}\u{201C}\u{201D}\u{2013}\u{2014}\u{AB}\u{BB}\
                              \u{A9}\u{2713}\u{416}\u{20AC}\u{2022}\u{301}";

/// **Characters an encoding lacks are transliterated by the table.** A built
/// page whose one row holds the characters [`TRANSLITERATED`] lists is
/// written in each of the twenty-eight single-byte encodings and the seven
/// multi-byte ones, and each character comes out as the design computes it
/// here from the vendored files — `UnicodeData.txt`'s decompositions and
/// categories, the `Latin-ASCII` rules and the encoding's index, each read by
/// this test: its own bytes where the encoding holds it; otherwise its full
/// decomposition a
/// character at a time, one the encoding holds kept, a mark dropped and any
/// other replaced by its rule where every character of it is held, in that
/// encoding's bytes and counted as transliterated; and `?`, counted as
/// unencodable, where that leaves a character without one or nothing at all.
/// Not asked, the tables give nothing, and every character an encoding lacks
/// is `?`. windows-1252's row is also held to the bytes the published tables
/// give it, written out.
#[test]
fn characters_an_encoding_lacks_are_transliterated_by_the_table() {
    let ucd = Ucd::read();
    let rules = latin_ascii();
    assert_eq!(rules.get(&'\u{141}').map(String::as_str), Some("L"));
    assert_eq!(rules.get(&'\u{201C}').map(String::as_str), Some("\""));
    assert_eq!(rules.get(&'\u{FE14}').map(String::as_str), Some(";"));
    assert_eq!(rules.get(&'\u{2192}').map(String::as_str), Some("->"));

    // The page: one glyph of a synthesised face a character, an advance
    // apart, but the combining acute, drawn over the bullet before it.
    let covered: String = TRANSLITERATED.chars().collect();
    let face = Face::new("Fixture Transliteration", &covered);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F1", b"FixtureTransliteration", &program));
    let texts: Vec<String> = TRANSLITERATED.chars().map(String::from).collect();
    let mut along = 0.0;
    let glyphs: Vec<PlacedGlyph<'_>> = texts
        .iter()
        .map(|text| {
            let c = text.chars().next().expect("a character");
            if c != '\u{301}' {
                along += ADVANCE;
            }
            PlacedGlyph {
                glyph: Glyph {
                    id: face.glyph_of(c).expect("the face covers the page"),
                    text,
                },
                x: along - ADVANCE,
                rise: 0.0,
            }
        })
        .collect();
    let mut content = Vec::new();
    assert!(builder.glyph_run(
        &mut content,
        b"F1",
        20.0,
        [1.0, 0.0, 0.0, 1.0, 72.0, 700.0],
        &glyphs
    ));
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    let bytes = builder.finish();
    let doc = written_support::authored("characters an encoding lacks", &bytes);
    let page = doc.page(0).expect("a page");
    assert_eq!(
        page.text().plain_text(),
        format!("{TRANSLITERATED}\n"),
        "one line, as drawn"
    );

    let (mut transliterated, mut unencodable) = (0, 0);
    let encoders = encoders();
    assert_eq!(encoders.len(), 28 + 7);
    for Encoder {
        encoding,
        holds,
        bytes,
    } in &encoders
    {
        // The design's transliteration, over the tables as read here.
        let replaced = |c: char| -> Option<String> {
            let mut out = String::new();
            for part in ucd.decomposed(u32::from(c)) {
                let part_c = char::from_u32(part)?;
                if holds(part) {
                    out.push(part_c);
                } else if !ucd.mark(part) {
                    let rule = rules.get(&part_c)?;
                    if !rule.chars().all(|r| holds(u32::from(r))) {
                        return None;
                    }
                    out.push_str(rule);
                }
            }
            (!out.is_empty()).then_some(out)
        };
        let mut want = String::new();
        let mut untried = String::new();
        let (mut given, mut lacked) = (0, 0);
        for c in TRANSLITERATED.chars() {
            if holds(u32::from(c)) {
                want.push(c);
                untried.push(c);
                continue;
            }
            untried.push('?');
            match replaced(c) {
                Some(text) => {
                    want.push_str(&text);
                    given += 1;
                }
                None => {
                    want.push('?');
                    lacked += 1;
                }
            }
        }
        want.push('\n');
        untried.push('\n');
        let laid = page.layout_text(&LayoutOptions {
            encoding: *encoding,
            ..LayoutOptions::default()
        });
        assert_eq!(laid.bytes, bytes(&want), "{}", encoding.name());
        assert_eq!(
            (laid.transliterated, laid.unencodable),
            (given, lacked),
            "{}",
            encoding.name()
        );
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        let not_asked = page.layout_text(&LayoutOptions {
            encoding: *encoding,
            transliterate: false,
            ..LayoutOptions::default()
        });
        assert_eq!(not_asked.bytes, bytes(&untried), "{}", encoding.name());
        assert_eq!(
            (not_asked.transliterated, not_asked.unencodable),
            (0, given + lacked),
            "{}",
            encoding.name()
        );
        transliterated += given;
        unencodable += lacked;
    }
    assert!(transliterated > 0 && unencodable > 0);

    // windows-1252, written out from the published tables: `ő` its `o`,
    // `ﬁ` its letters, `Ǆ` its `DZ` — its caron's letter decomposed too —
    // ANGSTROM SIGN its `A`, `Ł`, `đ` and `ı` their rules; OHM SIGN, the
    // check mark, the zhe and the acute alone `?`; the rest their bytes.
    let western = page.layout_text(&LayoutOptions {
        encoding: TextEncoding::SingleByte(SingleByte::Windows1252),
        ..LayoutOptions::default()
    });
    assert_eq!(
        western.bytes,
        b"a\xE9ofi\xB2\x85DZ\xBD\x99\xA0?AL\xF8\xDF\xC6\x9Cdi\x91\x92\x93\x94\x96\x97\xAB\xBB\xA9??\x80\x95?\n"
    );
    assert_eq!((western.transliterated, western.unencodable), (7, 4));
}
