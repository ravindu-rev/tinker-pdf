//! Plain text opened as a document, `Document::open_text`: the letters a file has, in
//! whichever encoding, each in its cell, a page to a form feed.
//!
//! The texts are written here, in each encoding by the test's own hand, and what is held
//! is what a reader sees: the lines and where on the page each of their characters
//! stands, the pages, and the pixels of what boxes are drawn with. All of it is the same
//! in the build that carries faces and in the one that carries none, which draws no
//! letter that its host has no face for.

#![cfg(feature = "text")]

mod written_support;

use tinker_pdf::standalone::TranslationDefect::{
    self, ControlDropped, EncodingGuessed, MalformedText,
};
use tinker_pdf::{
    ArchiveRefusal, ArchiveWarning, Document, OpenError, OpenOptions, RenderOptions,
    MAX_TEXT_CHARACTERS,
};
use tinker_pdf_filters::{crc32, deflate};
use written_support::synthesised;

/// The page box that a caller states none of, and the margin round it.
const PAGE: (f64, f64) = (432.0, 648.0);
const MARGIN: f64 = 36.0;

#[track_caller]
fn opened(bytes: &[u8]) -> Document {
    with(bytes, &OpenOptions::default())
}

#[track_caller]
fn with(bytes: &[u8], options: &OpenOptions) -> Document {
    Document::open_text(bytes, options).expect("a text opens")
}

/// The lines of each page as they are read back, the blank ones and what a line is
/// indented by aside.
fn pages(document: &Document) -> Vec<Vec<String>> {
    (0..document.page_count())
        .map(|page| document.page(page).expect("a page").text().plain_text())
        .map(|text| {
            let lines = text.lines().map(|line| line.trim().to_owned());
            lines.filter(|line| !line.is_empty()).collect()
        })
        .collect()
}

/// The bytes of the PDF that the text was made into.
fn pdf(document: &Document) -> &[u8] {
    document.cos().bytes()
}

/// The size of the first character of the first page.
fn size(document: &Document) -> f64 {
    let text = document.page(0).expect("a page").text();
    text.lines().first().expect("a line").chars[0].size
}

/// What the document says did not arrive as itself.
fn defects(document: &Document) -> Vec<(TranslationDefect, usize)> {
    let report = document
        .archive()
        .expect("a text is a synthesised document");
    let warnings = report.warnings().iter();
    warnings
        .filter_map(|warning| match warning {
            ArchiveWarning::Translation { defect, count, .. } => Some((*defect, *count)),
            _ => None,
        })
        .collect()
}

/// A character of a page and the column and the line it stands in, by the size of the
/// text and where the page's text begins; each held to standing there exactly.
#[track_caller]
fn cells(document: &Document, page: u32) -> Vec<(char, i64, i64)> {
    let page = document.page(page).expect("a page");
    let (text, (_, height)) = (page.text(), page.size());
    let lines = text.lines();
    let chars: Vec<_> = lines
        .iter()
        .flat_map(|line| line.chars.iter())
        .filter(|c| !c.text.trim().is_empty())
        .collect();
    let Some(size) = chars.first().map(|c| c.size) else {
        return Vec::new();
    };
    let on = |at: f64, step: f64| {
        let whole = (at / step).round();
        assert!(
            (at / step - whole).abs() < 0.02,
            "{at} is no multiple of {step}"
        );
        whole as i64
    };
    chars
        .iter()
        .map(|c| {
            assert!((c.size - size).abs() < 1e-3, "of two sizes");
            // The baseline is 836 thousandths of an em below the top of its line.
            let (x, y) = c.origin;
            let from_top = height - y - MARGIN - 0.836 * size;
            let c = c.text.chars().next().expect("a character");
            (c, on(x - MARGIN, 0.6 * size), on(from_top, 1.2 * size))
        })
        .collect()
}

/// Where the text of `line` stands: each of its characters but the spaces, a column on.
fn line_at(line: &str, column: i64, row: i64) -> Vec<(char, i64, i64)> {
    let chars = line.chars().enumerate().filter(|(_, c)| *c != ' ');
    chars.map(|(at, c)| (c, column + at as i64, row)).collect()
}

fn utf_16(text: &str, order: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let marked = std::iter::once(0xFEFF).chain(text.encode_utf16());
    marked.flat_map(order).collect()
}

fn utf_32(text: &str, order: fn(u32) -> [u8; 4]) -> Vec<u8> {
    let marked = std::iter::once(0xFEFF).chain(text.chars().map(u32::from));
    marked.flat_map(order).collect()
}

/// A text of windows-1252's characters, with a byte for each past ASCII.
fn windows_1252(text: &str) -> Vec<u8> {
    let byte = |c: char| match c {
        '€' => 0x80,
        '„' => 0x84,
        '…' => 0x85,
        '“' => 0x93,
        '”' => 0x94,
        '—' => 0x97,
        c => u8::try_from(u32::from(c)).expect("a character of Latin-1"),
    };
    text.chars().map(byte).collect()
}

/// **A text in each encoding that can be told opens to its text**: the same lines on the
/// same pages, in the same places, and the same document where it is the same text.
#[test]
fn a_text_in_each_encoding_opens_to_its_text() {
    let western = "Café „Zur Post“ — 3 €\nNaïve façade…\n\u{C}Zweite Seite: Größe ×2\n";
    let expected = [
        vec!["Café „Zur Post“ — 3 €", "Naïve façade…"],
        vec!["Zweite Seite: Größe ×2"],
    ];
    let everywhere = "Привет, мир\nΓειά σου\n日本語のテキスト\n\u{C}שלום עולם\n";
    let marked_utf_8 = [b"\xEF\xBB\xBF", western.as_bytes()].concat();
    let encodings = [
        ("UTF-8", western.as_bytes().to_vec(), vec![]),
        ("UTF-8 with a mark", marked_utf_8, vec![]),
        ("UTF-16LE", utf_16(western, u16::to_le_bytes), vec![]),
        ("UTF-16BE", utf_16(western, u16::to_be_bytes), vec![]),
        ("UTF-32LE", utf_32(western, u32::to_le_bytes), vec![]),
        ("UTF-32BE", utf_32(western, u32::to_be_bytes), vec![]),
        // A byte for each of the eleven that are past ASCII, and said to be a guess.
        (
            "windows-1252",
            windows_1252(western),
            vec![(EncodingGuessed, 11)],
        ),
    ];
    let mut first: Option<Vec<u8>> = None;
    for (name, bytes, said) in encodings {
        let document = opened(&bytes);
        assert_eq!(pages(&document), expected, "{name}");
        assert_eq!(defects(&document), said, "{name}");
        let document = synthesised(name, document);
        let first = first.get_or_insert_with(|| pdf(&document).to_vec());
        assert!(first == pdf(&document), "{name}: another document");
    }
    let all = "日本語のテキスト";
    for (name, bytes) in [
        ("UTF-8", everywhere.as_bytes().to_vec()),
        ("UTF-16LE", utf_16(everywhere, u16::to_le_bytes)),
        ("UTF-32BE", utf_32(everywhere, u32::to_be_bytes)),
    ] {
        let document = opened(&bytes);
        let read = pages(&document);
        assert_eq!(read[0], ["Привет, мир", "Γειά σου", all], "{name}");
        assert_eq!(read[1], ["שלום עולם"], "{name}");
        assert_eq!(defects(&document), [], "{name}");
    }
}

/// What is broken of a text is U+FFFD and counted, and does not have the rest of it be
/// read in another encoding.
#[test]
fn what_is_malformed_is_replaced_and_counted() {
    let cut = "naïve façade, größer".as_bytes();
    /// A text's bytes, what is read of them, and what is said of that.
    type Case<'t> = (&'t [u8], &'t str, &'t [(TranslationDefect, usize)]);
    let cases: [Case<'_>; 7] = [
        // The last character of a text cut off inside it.
        (
            &"größer €".as_bytes()[..11],
            "größer \u{FFFD}",
            &[(MalformedText, 1)],
        ),
        // One byte of a text overwritten, among more that are whole.
        (
            &[cut, b" \xFF."].concat(),
            "naïve façade, größer \u{FFFD}.",
            &[(MalformedText, 1)],
        ),
        // As many broken as whole, and it is nothing of the kind.
        (b"\xC3\xA9 \xE9", "Ã© é", &[(EncodingGuessed, 3)]),
        // Half of a pair, and half of a unit.
        (
            b"\xFF\xFEa\0\x3D\xD8b\0",
            "a\u{FFFD}b",
            &[(MalformedText, 1)],
        ),
        (b"\xFE\xFF\0a\0", "a\u{FFFD}", &[(MalformedText, 1)]),
        // No scalar value, and two bytes of one.
        (
            b"\0\0\xFE\xFF\0\0\0a\0\x11\0\0\0\0",
            "a\u{FFFD}\u{FFFD}",
            &[(MalformedText, 2)],
        ),
        // A mark is believed, however little of the rest is what it says.
        (
            b"\xEF\xBB\xBF\xE9\xE8",
            "\u{FFFD}\u{FFFD}",
            &[(MalformedText, 2)],
        ),
    ];
    for (bytes, expected, said) in cases {
        let document = opened(bytes);
        assert_eq!(pages(&document), [[expected]], "{bytes:02X?}");
        assert_eq!(defects(&document), said, "{bytes:02X?}");
    }
}

/// **Every character stands in a cell of its own**, three fifths of an em wide and one
/// and a fifth high, wherever its line is, so that what a text aligns is aligned.
#[test]
fn every_character_stands_in_its_cell() {
    let text = "iiii WWWW\n  if (x) {\n\n    return \"mw\";\n";
    let document = opened(text.as_bytes());
    let expected: Vec<_> = text
        .lines()
        .enumerate()
        .flat_map(|(row, line)| line_at(line, 0, row as i64))
        .collect();
    assert_eq!(cells(&document, 0), expected);
    // The font says that it is of one width, and is Courier.
    let page = document.page(0).expect("a page").text();
    let font = page.lines().first().expect("a line").chars[0].font.clone();
    assert_eq!(font.as_deref(), Some("Courier"));
}

/// **A line ends however it is ended**, and the last one where the file does: the same
/// document of each, and a blank line of two ends.
#[test]
fn a_line_ends_with_each_of_its_ends() {
    let lines = ["one", "two", "", "three"];
    let first = opened(lines.join("\n").as_bytes());
    assert_eq!(pages(&first), [["one", "two", "three"]]);
    let rows: Vec<i64> = cells(&first, 0).iter().map(|cell| cell.2).collect();
    assert_eq!(rows, [0, 0, 0, 1, 1, 1, 3, 3, 3, 3, 3]);
    for end in [
        "\n", "\r", "\r\n", "\u{B}", "\u{85}", "\u{2028}", "\u{2029}",
    ] {
        for last in ["", end] {
            let document = opened((lines.join(end) + last).as_bytes());
            assert!(pdf(&document) == pdf(&first), "{end:?}, {last:?}");
            assert_eq!(defects(&document), [], "{end:?}");
        }
    }
    // Each its own in one file, and the end of a page between a line's two.
    let mixed = opened(b"one\rtwo\r\n\nthree");
    assert!(pdf(&mixed) == pdf(&first));
    assert_eq!(pages(&opened(b"one\r\x0C\ntwo")), [["one"], ["two"]]);
}

/// **A page to a form feed**, however little is on it: only form feeds are blank pages,
/// and what is blank behind the last one is no page.
#[test]
fn a_form_feed_ends_its_page() {
    let blank: Vec<String> = Vec::new();
    let page = |line: &str| vec![line.to_owned()];
    for (text, expected) in [
        ("a\u{C}b", vec![page("a"), page("b")]),
        ("a\u{C}b\u{C}", vec![page("a"), page("b")]),
        ("a\n\u{C}\nb\n\u{C}\n\n", vec![page("a"), page("b")]),
        ("a\u{C}\u{C}b", vec![page("a"), blank.clone(), page("b")]),
        ("\u{C}a", vec![blank.clone(), page("a")]),
        ("\u{C}", vec![blank.clone()]),
        ("\u{C}\u{C}\u{C}", vec![blank.clone(); 3]),
        ("\u{C}\n \u{C}\n", vec![blank.clone(); 2]),
        ("\n\n", vec![blank.clone()]),
        // A mark and nothing after it is a text without a letter.
        ("\u{FEFF}", vec![blank.clone()]),
    ] {
        let document = opened(text.as_bytes());
        assert_eq!(pages(&document), expected, "{text:?}");
        synthesised("a page to a form feed", document);
    }
    // A page's own first line is its first, and blank lines in front of it have room.
    let document = opened(b"a\x0C\n\nb");
    assert_eq!(cells(&document, 1), [('b', 0, 2)]);
}

/// A printer's pages, 60 lines of 72 columns with blank ones to fill the paper, are each
/// one page here, set as small as has them be; and a page that is longer than any
/// printer's goes on on the next.
#[test]
fn a_printers_pages_are_pages() {
    let line = |row: usize| format!("{row:>3} {}\n", "x".repeat(68));
    let sheet: String = (0..56).map(line).collect::<String>() + "\n\n\n\n\u{C}";
    let document = opened(sheet.repeat(3).as_bytes());
    let read = pages(&document);
    assert_eq!(read.len(), 3);
    assert!(read.iter().all(|page| page.len() == 56));
    let last = *cells(&document, 2).last().expect("a character");
    assert_eq!(last, ('x', 71, 55));

    let long: String = (0..150).map(line).collect::<String>() + "\u{C}after";
    let document = opened(long.as_bytes());
    let read = pages(&document);
    assert_eq!(read.concat().len(), 151);
    assert_eq!(read.last().expect("a page"), &["after"]);
    assert!(read.len() > 3, "{} pages", read.len());
}

/// A tab goes on to the next eighth column.
#[test]
fn a_tab_goes_to_the_next_stop() {
    let document = opened(b"\ta\nab\tc\n1234567\t8\n12345678\t9\n\t \tx");
    let expected = [
        line_at("a", 8, 0),
        line_at("ab", 0, 1),
        line_at("c", 8, 1),
        line_at("1234567", 0, 2),
        line_at("8", 8, 2),
        line_at("12345678", 0, 3),
        line_at("9", 16, 3),
        line_at("x", 16, 4),
    ];
    assert_eq!(cells(&document, 0), expected.concat());
}

/// **What only steers a machine is not set**, and is counted: NUL and every other
/// control character, a terminal's sequences whole, and code points that are none.
#[test]
fn what_steers_a_machine_is_dropped_and_counted() {
    for (text, expected, dropped) in [
        ("a\0b\u{7}c\u{7F}d\u{9F}e", "abcde", 4),
        // UTF-16 that nothing marks, of letters of ASCII.
        ("h\0i\0", "hi", 2),
        ("\u{1B}[1;31merror\u{1B}[0m: \u{1B}[Kno", "error: no", 3),
        ("\u{9B}4mx", "x", 1),
        // An escape that begins no sequence, and one the text ends in.
        ("\u{1B}x\u{1B}[12", "x[12", 2),
        ("a\u{FFFF}b\u{FDD0}c", "abc", 2),
        // Struck over: emboldened, underlined before and after, and gone back over.
        (
            "N\u{8}NA\u{8}A _\u{8}f\u{8}f g\u{8}_ ab\u{8}\u{8}cd",
            "NA f g cd",
            0,
        ),
        ("\u{8}\u{8}a\u{8}", "a", 0),
        ("a\t\u{8}b", "a      b", 0),
    ] {
        let document = opened(text.as_bytes());
        assert_eq!(pages(&document), [[expected]], "{text:?}");
        let said: &[_] = if dropped == 0 {
            &[]
        } else {
            &[(ControlDropped, dropped)]
        };
        assert_eq!(defects(&document), said, "{text:?}");
    }
}

/// The text of a page's lines and how wide the widest is, in columns; each held to
/// standing between the margins.
#[track_caller]
fn within_margins(document: &Document, page: (f64, f64)) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut widest = 0;
    for index in 0..document.page_count() {
        let text = document.page(index).expect("a page").text();
        for line in text.lines() {
            for c in &line.chars {
                let (x, y) = c.origin;
                assert!(x >= MARGIN - 0.01, "{:?} at {x}", c.text);
                let right = x + 0.6 * c.size;
                assert!(
                    right <= page.0 - MARGIN + 0.01,
                    "{:?} ends at {right}",
                    c.text
                );
                assert!(y > MARGIN && y < page.1 - MARGIN, "{:?} at {y}", c.text);
            }
            widest = widest.max(line.text.trim_end().chars().count());
            out.push(line.text.trim_end().to_owned());
        }
    }
    (out, widest)
}

/// **A line longer than the page goes on below it**: broken at a space, and inside a
/// word that is longer than a line, with nothing cut and nothing past the margin.
#[test]
fn a_long_line_goes_on_below() {
    let words: Vec<String> = (0..60).map(|at| format!("word{at}")).collect();
    let url = "https://example.com/".to_owned() + &"path/".repeat(60);
    let text = format!("{}\n{url}\nshort\n", words.join(" "));
    let document = opened(text.as_bytes());
    let (lines, widest) = within_margins(&document, PAGE);
    // At twelve points a line of this page is fifty characters.
    assert_eq!(widest, 50);
    let joined = lines.concat();
    let letters = |text: &str| text.split_whitespace().collect::<String>();
    assert_eq!(letters(&joined), letters(&text));
    let first: Vec<&str> = lines[0].split(' ').collect();
    assert!(words.starts_with(&first.iter().map(|w| w.to_string()).collect::<Vec<_>>()));
    assert_eq!(lines.last().map(String::as_str), Some("short"));
    // A paragraph to a line is a text of long lines, and set at the size asked for.
    let size = size(&document);
    assert!((size - 12.0).abs() < 1e-6, "{size}");
}

/// **A text that was laid out to eighty columns keeps its lines**: it is set as small as
/// has them fit, whatever the page and the size asked for, and never below half of that.
#[test]
fn a_text_of_eighty_columns_keeps_its_lines() {
    let ruled = |columns: usize| -> String {
        let line: String = ('a'..='z').cycle().take(columns).collect();
        format!("{line}\n").repeat(12)
    };
    let measured = |text: &str, page: (f64, f64), size: f64| {
        let mut options = OpenOptions::at_page(page.0, page.1);
        options.font_size = size;
        let document = with(text.as_bytes(), &options);
        let (lines, widest) = within_margins(&document, page);
        (lines.len(), widest, self::size(&document))
    };
    let letter = (612.0, 792.0);
    for columns in 1..=80 {
        for (page, asked) in [
            (PAGE, 12.0),
            (letter, 12.0),
            (letter, 10.0),
            ((431.7, 640.3), 11.3),
        ] {
            let (lines, widest, set) = measured(&ruled(columns), page, asked);
            let fits = (page.0 - 2.0 * MARGIN) / (0.6 * columns as f64);
            let wanted = if fits >= asked { asked } else { fits };
            if wanted < asked / 2.0 {
                continue;
            }
            assert_eq!(
                (lines, widest),
                (12, columns),
                "{columns} columns on {page:?}"
            );
            // To a hundredth, and never up.
            assert!(
                set <= wanted + 1e-9 && set > wanted - 0.011,
                "{set}, not {wanted}"
            );
        }
    }
    // Lines of more than a page of any printer are broken, at the size asked for.
    assert_eq!(measured(&ruled(81), PAGE, 12.0), (24, 50, 12.0));
    // One of them among many that keep their lines breaks alone.
    let one = ruled(79) + &ruled(200)[..201];
    let (lines, widest, set) = measured(&one, PAGE, 12.0);
    assert!(
        (lines, widest) == (15, 79) && set < 8.0,
        "{lines}, {widest}, {set}"
    );
    // On a page as narrow as a telephone the lines would be of letters two points high.
    assert_eq!(
        measured(&ruled(80), (200.0, 400.0), 12.0),
        (12 * 5, 17, 12.0)
    );
}

/// The first page at four pixels to a point: its width, its height, and how light each
/// pixel is, which are all grey.
fn rendered(document: &Document) -> (usize, usize, Vec<u8>) {
    let options = RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    };
    let image = document.page(0).expect("a page").render(&options);
    let rows = image.data.chunks_exact(image.stride);
    let pixels = rows.flat_map(|row| {
        row[..image.width as usize * image.components()].chunks(image.components())
    });
    let light = pixels
        .map(|pixel| {
            assert!(pixel[0] == pixel[1] && pixel[1] == pixel[2], "{pixel:?}");
            pixel[0]
        })
        .collect();
    (image.width as usize, image.height as usize, light)
}

/// **What boxes are drawn with is drawn, in every build, and meets**: a frame is one line
/// from corner to corner, over the characters it is made of and down the lines, and each
/// of them is still a character of the text.
#[test]
fn boxes_are_drawn_and_hold_together() {
    let text = "┌──────┐\n│ text │\n├──────┤\n└──────┘\n█▀▄░\n";
    let document = opened(text.as_bytes());
    assert_eq!(
        pages(&document)[0],
        ["┌──────┐", "│ text │", "├──────┤", "└──────┘", "█▀▄░"]
    );
    let report = document.archive().expect("a report");
    assert_eq!(report.warnings(), [], "a character went undrawn");

    // Twelve points at 288 to the inch: a cell is 28.8 pixels by 57.6.
    let (width, _, grey) = rendered(&document);
    let (left, top, across, down) = (144.0, 144.0, 28.8, 57.6);
    let ink = |column: f64, row: f64| {
        let (x, y) = (left + column * across, top + row * down);
        grey[y as usize * width + x as usize]
    };
    // From the middle of the first cell to the middle of the last: black all the way.
    for step in 0..=700 {
        let along = 0.5 + f64::from(step) / 100.0;
        for row in [0.5, 2.5, 3.5] {
            assert!(ink(along, row) < 60, "a gap at column {along}, row {row}");
        }
    }
    for step in 0..=300 {
        let along = 0.5 + f64::from(step) / 100.0;
        for column in [0.5, 7.5] {
            assert!(
                ink(column, along) < 60,
                "a gap at row {along}, column {column}"
            );
        }
    }
    // Inside the frame, and beside it, is paper.
    for (column, row) in [(1.5, 1.05), (6.6, 1.5), (0.5, 0.1), (8.3, 0.5), (3.5, 3.9)] {
        assert_eq!(ink(column, row), 255, "ink at column {column}, row {row}");
    }
    // The blocks: all of a cell, its upper half and its lower, and a quarter of it.
    for (column, upper, lower) in [(0.5, 0, 0), (1.5, 0, 255), (2.5, 255, 0)] {
        assert_eq!(
            (ink(column, 4.2), ink(column, 4.8)),
            (upper, lower),
            "{column}"
        );
    }
    let shade: Vec<u8> = (0..400)
        .map(|at| {
            ink(
                3.0 + f64::from(at % 20) / 20.0,
                4.0 + f64::from(at / 20) / 20.0,
            )
        })
        .collect();
    let mean = shade.iter().map(|&v| f64::from(v)).sum::<f64>() / 400.0;
    assert!((150.0..230.0).contains(&mean), "{mean}");
}

/// A text of nothing but box characters is the same document in every build: its size and
/// its pixels here are both builds'.
#[test]
fn boxes_are_the_same_in_every_build() {
    let all: String = (0x2500..0x25A0)
        .map(|code| char::from_u32(code).expect("a character"))
        .collect::<Vec<_>>()
        .chunks(16)
        .map(|row| row.iter().collect::<String>() + "\n")
        .collect();
    let document = opened(all.as_bytes());
    assert_eq!(pages(&document)[0].concat(), all.replace('\n', ""));
    let (width, height, grey) = rendered(&document);
    let digest = grey.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &pixel| {
        (hash ^ u64::from(pixel)).wrapping_mul(0x0100_0000_01b3)
    });
    assert_eq!((width, height, digest), (1728, 2592, BOXES));
}

/// The digest of those pixels.
const BOXES: u64 = 0x5a2f_e044_99bf_c449;

/// What is asked of the bytes by other doors: a gzip file is the text it wraps; no bytes
/// are no text; and a text is no document to an open that is not told it is one.
#[test]
fn a_text_opens_by_name_and_no_other_way() {
    let text = b"one\n\x0Ctwo\n";
    let mut gzip = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    gzip.extend_from_slice(&deflate(text));
    gzip.extend_from_slice(&crc32(text).to_le_bytes());
    gzip.extend_from_slice(&(text.len() as u32).to_le_bytes());
    let wrapped = opened(&gzip);
    assert!(pdf(&wrapped) == pdf(&opened(text)));
    assert_eq!(wrapped.gzip_layers(), 1);
    let refusal = |bytes: &[u8]| Document::open_text(bytes, &OpenOptions::default()).err();
    assert_eq!(refusal(b""), Some(OpenError::Empty));
    assert!(matches!(refusal(&gzip[..20]), Some(OpenError::Gzip(_))));
    assert_eq!(
        Document::open(text.as_slice()).err(),
        Some(OpenError::NotAPdf)
    );
    // Options that cannot be used are named, and the text set without them.
    let mut options = OpenOptions::at_page(-1.0, 300.0);
    options.font_size = f64::NAN;
    let document = with(text, &options);
    let warnings = document.archive().expect("a report").warnings();
    let unusable = warnings
        .iter()
        .filter(|w| matches!(w, ArchiveWarning::UnusableOption(_)));
    assert_eq!(unusable.count(), 2);
    assert_eq!(document.page(0).expect("a page").size(), (PAGE.0, 300.0));
}

/// **A text past the cap is refused by name**, whatever its characters are: letters of
/// one line, the ends of many, and what a tab comes to; and so is one of more pages than
/// a layout has, which a file of nothing but form feeds comes to first.
#[test]
fn a_text_past_the_cap_is_refused() {
    let refused = Some(OpenError::UnsupportedArchive(ArchiveRefusal::TooLarge));
    for text in [
        "x".repeat(MAX_TEXT_CHARACTERS + 1),
        "y\n".repeat(MAX_TEXT_CHARACTERS / 2 + 1),
        // Eight characters to a byte.
        "\t".repeat(MAX_TEXT_CHARACTERS / 8 + 1) + "z",
        "\u{C}".repeat(65_537),
    ] {
        let opened = Document::open_text(text.into_bytes(), &OpenOptions::default());
        assert_eq!(opened.err(), refused);
    }
}
