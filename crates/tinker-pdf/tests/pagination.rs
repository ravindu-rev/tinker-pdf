//! Headers, footers and page numbers on the pages of an opened document
//! (`docs/features/editing.md`, *Headers and footers*).
//!
//! What is put on a page is read back from the saved file, a character at a
//! time, against places worked out here from the page's size, the margins and
//! a face whose every letter is half an em wide. What is taken off again is
//! held to the page as it was: the same objects, and the same picture.

mod epub_support;
mod pdfa_support;
mod render_support;
mod written_support;

use std::path::PathBuf;

use epub_support::typeface::Face;
use render_support::{naming_again, pixel, raw_pdf, raw_stream, same_picture};
use tinker_pdf::pagination::{
    Band, BatesCounter, HeaderFooter, PageSet, PaginationError, Parity, TokenProblem, Tokens,
};
use tinker_pdf::typeset::{BaseDirection, TextFont, TextStyle};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, Bitmap, Date, DeviceSpace, Document,
    DocumentBuilder, DocumentEditor, InferenceOptions, ObjRef, Object, RenderOptions,
    StampPlacement, Stamps, TextChar, TextLine, WriteMode, WriteOptions,
};
use tinker_pdf_cos::write::write_object;
use written_support::{authored, rewritten};

/// A day whose parts all differ, and none of two digits.
const DATE: Date = Date {
    year: 2026,
    month: 3,
    day: 9,
    hour: 7,
    minute: 5,
    second: 4,
    utc_offset_minutes: Some(0),
};

/// The pages from `first` to `last`, on `parity`'s side.
fn pages(first: u32, last: impl Into<Option<u32>>, parity: Parity) -> PageSet {
    let last = last.into();
    PageSet {
        first,
        last,
        parity,
    }
}

/// A text, the pages it is on, the number of the first where it is given one,
/// and what it says on some of the pages of a document of twelve.
type Expanded = (
    &'static str,
    PageSet,
    Option<u32>,
    &'static [(u32, &'static str)],
);

/// **Each token stands for what it says on each page of its set, and nothing
/// is said on another.**
#[test]
fn tokens_expand_per_page() {
    let labels: Vec<String> = [
        "i", "ii", "iii", "1", "2", "3", "4", "5", "6", "A-1", "A-2", "",
    ]
    .map(str::to_owned)
    .to_vec();
    let all = pages(0, None, Parity::All);
    let table: [Expanded; 14] = [
        (
            "Page {page} of {pages}",
            all,
            None,
            &[(0, "Page 1 of 12"), (11, "Page 12 of 12")],
        ),
        // A run is numbered by its places, or from a number given to it.
        (
            "{page}/{last}/{pages}",
            pages(2, 6, Parity::All),
            None,
            &[(2, "3/7/12"), (6, "7/7/12")],
        ),
        (
            "{page}/{last}/{pages}",
            pages(2, 6, Parity::All),
            Some(1),
            &[(2, "1/5/12"), (3, "2/5/12"), (6, "5/5/12")],
        ),
        // One past the document's end ends with it.
        (
            "{page} of {last}",
            pages(10, 40, Parity::All),
            Some(5),
            &[(10, "5 of 6"), (11, "6 of 6")],
        ),
        // Every other page keeps the number it has among all of them.
        (
            "{page} of {last}",
            pages(1, None, Parity::Odd),
            Some(1),
            &[(2, "2 of 11"), (4, "4 of 11"), (10, "10 of 11")],
        ),
        (
            "{page}",
            pages(1, 5, Parity::Even),
            None,
            &[(1, "2"), (3, "4"), (5, "6")],
        ),
        // The counter counts the pages the text is on.
        ("{bates}", all, None, &[(0, "EX0098-a"), (3, "EX0101-a")]),
        (
            "{bates}",
            pages(1, None, Parity::Odd),
            None,
            &[(2, "EX0098-a"), (6, "EX0100-a")],
        ),
        (
            "{bates}",
            pages(2, 5, Parity::Even),
            None,
            &[(3, "EX0098-a"), (5, "EX0099-a")],
        ),
        (
            "{page:i} {page:I} {page:a} {page:A} {page:000} {last:I} {pages:0000}",
            all,
            Some(26),
            &[(1, "xxvii XXVII aa AA 027 XXXVII 0012")],
        ),
        (
            "{label}",
            all,
            None,
            &[(1, "ii"), (3, "1"), (9, "A-1"), (11, "")],
        ),
        (
            "{date} {date:D.M.YYYY} {date:DD/MM/YY hh:mm:ss} {date:h-m-s} {date:YYYY年M月D日}",
            all,
            None,
            &[(
                5,
                "2026-03-09 9.3.2026 09/03/26 07:05:04 7-5-4 2026年3月9日",
            )],
        ),
        (
            "{file} {file:stem}",
            all,
            None,
            &[(5, "annual.report.pdf annual.report")],
        ),
        ("{{page}} {{{page}}}\n", all, None, &[(0, "{page} {1}\n")]),
    ];
    for (text, pages, start, expected) in table {
        let mut tokens = Tokens::new(DATE);
        tokens.pages = pages;
        tokens.start = start;
        tokens.file = Some("annual.report.pdf".to_owned());
        tokens.bates = Some(BatesCounter {
            prefix: "EX".to_owned(),
            suffix: "-a".to_owned(),
            digits: 4,
            start: 98,
        });
        for &(index, said) in expected {
            let expanded = tokens.expand(text, index, 12, &labels);
            assert_eq!(expanded, Ok(Some(said.to_owned())), "{text} on {index}");
        }
        for index in 0..14 {
            let says = tokens.expand(text, index, 12, &labels).expect("it is one");
            let on = index < 12 && pages.contains(index);
            assert_eq!(says.is_some(), on, "{text} on {index}");
        }
    }
    // A document with no labels has its places for them, and a name with no
    // extension is its own stem.
    let mut tokens = Tokens::new(DATE);
    for (name, stem) in [("README", "README"), (".pdf", ".pdf"), ("a.b", "a")] {
        tokens.file = Some(name.to_owned());
        let said = tokens.expand("{label} {file:stem}", 6, 12, &[]);
        assert_eq!(said, Ok(Some(format!("7 {stem}"))));
    }
}

/// What stands for nothing is refused, with where it is.
#[test]
fn a_token_there_is_none_of_is_refused() {
    let tokens = Tokens::new(DATE);
    let format = |format: &str| TokenProblem::Format(format.to_owned());
    for (text, at, problem) in [
        ("Page {page", 5, TokenProblem::Unclosed),
        ("Page page}", 9, TokenProblem::Unopened),
        ("é {Page}", 3, TokenProblem::Unknown("Page".to_owned())),
        ("{}", 0, TokenProblem::Unknown(String::new())),
        ("{page}{page:x}", 6, format("x")),
        ("{page:}", 0, format("")),
        ("{pages:01}", 0, format("01")),
        ("{label:i}", 0, format("i")),
        ("{date:}", 0, format("")),
        ("{date:MMMM}", 0, format("MMMM")),
        ("{date:YYYY-W}", 0, format("YYYY-W")),
        ("{file}", 0, TokenProblem::NoFileName),
        ("{{{bates}", 2, TokenProblem::NoCounter),
    ] {
        let error = tokens.expand(text, 0, 1, &[]).expect_err(text);
        assert_eq!((error.at, &error.problem), (at, &problem), "{text}");
        // One the page does not have is refused as well.
        assert_eq!(tokens.expand(text, 1, 1, &[]), Err(error));
    }
}

/// How large the pages here are, and the margins, all different: left, bottom,
/// right and top.
const SIZE: (f64, f64) = (300.0, 400.0);
const MARGINS: [f64; 4] = [20.0, 30.0, 40.0, 50.0];

/// Text at 10 points in a face whose letters are all 5 points wide at that
/// size, and reach 8 above the baseline and 2 below it.
fn style() -> TextStyle {
    let covers: String = (' '..='~').collect();
    let face = TextFont::new(Face::new("Plain", &covers).build()).expect("a face");
    TextStyle::new(&face, 10.0)
}

fn band(left: &str, center: &str, right: &str) -> Band {
    let [left, center, right] = [left, center, right].map(str::to_owned);
    Band {
        left,
        center,
        right,
    }
}

/// A header and a footer, with the margins above.
fn texts(header: Band, footer: Band) -> HeaderFooter {
    let mut texts = HeaderFooter::new(Tokens::new(DATE));
    texts.header = header;
    texts.footer = footer;
    texts.margins = MARGINS;
    texts
}

/// `count` pages, each with its number and a bar.
fn report(label: &str, count: u32, tagged: bool) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..count {
        builder.add_page(SIZE.0, SIZE.1, |drawn| {
            let draw = |drawn: &mut tinker_pdf::PageBuilder| {
                drawn.text(b"F", 12.0, 100.0, 200.0, &format!("Body {page}"));
                drawn.fill_rect(100.0, 150.0, 60.0, 20.0, 0.5);
            };
            match tagged {
                true => drawn.tagged(b"P", draw),
                false => draw(drawn),
            }
        });
    }
    authored(label, builder.finish())
}

/// `editor`'s document saved as `mode` says, and read again.
#[track_caller]
fn saved(label: &str, document: &Document, editor: &DocumentEditor, mode: WriteMode) -> Document {
    let options = WriteOptions {
        mode,
        ..WriteOptions::default()
    };
    let input = document.cos().bytes().to_vec();
    rewritten(label, input, editor.save(&options))
}

/// The lines page `index` draws, its artifacts among them, which
/// [`tinker_pdf::Page::text`] leaves out.
fn read(document: &Document, index: u32) -> Vec<TextLine> {
    let page = document.page(index).expect("the page");
    let all = InferenceOptions {
        hide_structure: true,
    };
    let blocks = page.inferred_order(&all).blocks.into_iter();
    blocks.flat_map(|block| block.lines).collect()
}

/// What they say, from the top of the page down.
fn lines(document: &Document, index: u32) -> Vec<String> {
    let mut lines = read(document, index);
    let y = |line: &TextLine| line.chars.first().map_or(0.0, |c| c.origin.1);
    lines.sort_by(|a, b| y(b).total_cmp(&y(a)));
    let said = lines.iter().map(|line| line.text.trim_end().to_owned());
    said.collect()
}

/// Their characters, without those reading them adds.
fn chars(document: &Document, index: u32) -> Vec<TextChar> {
    let chars = read(document, index)
        .into_iter()
        .flat_map(|line| line.chars);
    chars.filter(|c| !c.inserted).collect()
}

fn drawn(document: &Document, index: u32) -> Bitmap {
    let page = document.page(index).expect("the page");
    page.render(&RenderOptions::default())
}

/// The operators page `index` runs.
fn content(document: &Document, index: u32) -> String {
    let cos = document.cos();
    let page = tinker_pdf_cos::pages::at(cos, index).expect("the page");
    String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(cos, &page)).into_owned()
}

/// `object`, one of `document`'s, as it is written.
fn written(document: &Document, object: &Object) -> String {
    let mut out = Vec::new();
    write_object(&mut out, object, document.cos().names_table());
    String::from_utf8_lossy(&out).into_owned()
}

/// How many of `document`'s objects have `key`.
fn having(document: &Document, key: &[u8]) -> usize {
    let cos = document.cos();
    let key = cos.intern(key);
    (1..=cos.max_object_number())
        .filter_map(|number| cos.get(ObjRef::new(number, 0)).ok())
        .filter(|object| object.as_dict().is_some_and(|dict| dict.get(key).is_some()))
        .count()
}

/// How many objects `document` has.
fn objects(document: &Document) -> usize {
    let cos = document.cos();
    (1..=cos.max_object_number())
        .filter(
            |number| matches!(cos.get(ObjRef::new(*number, 0)), Ok(object) if !object.is_null()),
        )
        .count()
}

/// Where each letter of `said` stands, which page `index` draws as one run of
/// letters after another, and that each is as wide as the face says.
#[track_caller]
fn at(document: &Document, index: u32, said: &str) -> (f64, f64) {
    let read = chars(document, index);
    let wanted: Vec<String> = said.chars().map(String::from).collect();
    let found = read
        .windows(wanted.len())
        .find(|run| run.iter().map(|c| &c.text).eq(&wanted))
        .unwrap_or_else(|| panic!("\"{said}\" is not on page {index}"));
    let start = found[0].origin;
    for (at, c) in (0u32..).zip(found) {
        let expected = (start.0 + 5.0 * f64::from(at), start.1);
        let off = (c.origin.0 - expected.0).hypot(c.origin.1 - expected.1);
        assert!(off < 0.01, "{:?} of \"{said}\"", c.origin);
        assert!(c.artifact && c.mcid.is_none(), "{c:?}");
    }
    start
}

#[track_caller]
fn near(found: (f64, f64), expected: (f64, f64)) {
    let off = (found.0 - expected.0).hypot(found.1 - expected.1);
    assert!(off < 0.01, "{found:?} is not {expected:?}");
}

/// **What stands at the top and the foot of a tagged page is none of its
/// content, and stands where the margins say**: each of the page's characters
/// is in an element or in an artifact, the artifacts are no part of an element
/// and say which edge of the page they are at and what box holds them, and the
/// document breaks no rule it kept.
#[test]
fn headers_and_footers_pass_the_artifact_rules() {
    let document = report("a tagged report", 3, true);
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        findings.map(|finding| finding.kind).collect::<Vec<_>>()
    };
    let settings = texts(
        band("Annual report", "CDE", "9 March"),
        band("", "{page} of {pages}", "{label}"),
    );
    let mut editor = document.editor();
    let laid = settings.add(&mut editor, &style()).expect("it is drawn");
    assert_eq!(laid.pages, [0, 1, 2]);
    assert!(laid.without_room.is_empty() && laid.missing.is_empty());
    let made = saved(
        "a report with headers",
        &document,
        &editor,
        WriteMode::Rewrite,
    );
    assert_eq!(kinds(&made), kinds(&document));
    let tree = made.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let [left, bottom, right, top] = MARGINS;
    let middle = left + (SIZE.0 - left - right) / 2.0;
    // The top of a letter is under the top margin, and its foot on the bottom
    // one.
    let (header, footer) = (SIZE.1 - top - 8.0, bottom + 2.0);
    for index in 0..3 {
        let number = format!("{} of 3", index + 1);
        let label = (index + 1).to_string();
        near(at(&made, index, "Annual report"), (left, header));
        near(at(&made, index, "CDE"), (middle - 7.5, header));
        near(at(&made, index, "9 March"), (SIZE.0 - right - 35.0, header));
        near(at(&made, index, &number), (middle - 15.0, footer));
        let last = chars(&made, index).pop().expect("the label");
        assert_eq!(last.text, label);
        near(last.origin, (SIZE.0 - right - 5.0, footer));

        // The page's own text is in its element, and the rest in none.
        let body = format!("Body {index}");
        for c in chars(&made, index) {
            assert_ne!(c.artifact, c.mcid.is_some(), "{c:?}");
        }
        let text = made.page(index).expect("the page").text();
        assert_eq!(text.plain_text().trim(), body);
        let read = tree.text_for_page(index, &text);
        assert_eq!((read.orphans, read.warnings.len()), (0, 0));

        // Neither is inside an element's content, and each says what it is.
        let content = content(&made, index);
        let mut open = 0i32;
        let mut artifacts = Vec::new();
        for line in content.lines() {
            if line.starts_with("/Artifact") {
                assert_eq!(open, 0, "{content}");
                artifacts.push(line.replace(" /", "/"));
            }
            open += i32::from(line.ends_with("BDC") || line.ends_with("BMC"));
            open -= i32::from(line.trim() == "EMC");
        }
        assert_eq!(open, 0, "{content}");
        let list = |kind: &str, edge: &str, bounds: [f64; 4]| {
            let bounds = bounds.map(|value| value.to_string()).join(" ");
            format!(
                "/Artifact <</Type/Pagination/Subtype/{kind}/Attached [/{edge}]/BBox [{bounds}]>> \
                 BDC"
            )
        };
        let across = [left, SIZE.0 - right];
        assert_eq!(
            artifacts,
            [
                list(
                    "Header",
                    "Top",
                    [across[0], header - 2.0, across[1], header + 8.0]
                ),
                list(
                    "Footer",
                    "Bottom",
                    [middle - 15.0, bottom, across[1], bottom + 10.0]
                ),
            ]
        );
    }
}

/// They stand as the page is read, whatever turn and crop box it has.
#[test]
fn headers_stand_where_the_page_is_shown() {
    let settings = texts(band("Left", "", "Right"), band("", "{page}", ""));
    let blank = |label: &str, (width, height): (f64, f64)| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(width, height, |_| {});
        authored(label, builder.finish())
    };
    let twin = blank("a page upright", SIZE);
    let mut editor = twin.editor();
    settings.add(&mut editor, &style()).expect("it is drawn");
    let twin = saved(
        "a page upright with a header",
        &twin,
        &editor,
        WriteMode::Rewrite,
    );
    for turn in [90, 180, 270] {
        let (across, up) = match turn {
            180 => SIZE,
            _ => (SIZE.1, SIZE.0),
        };
        let document = blank("a page turned", (across + 40.0, up + 60.0));
        let mut editor = document.editor();
        assert!(editor.set_crop_box(0, 10.0, 25.0, 10.0 + across, 25.0 + up));
        assert!(editor.rotate_page(0, turn));
        settings.add(&mut editor, &style()).expect("it is drawn");
        let what = format!("a page turned by {turn} with a header");
        let made = saved(&what, &document, &editor, WriteMode::Rewrite);
        same_picture(drawn(&made, 0), drawn(&twin, 0), &what);
        assert_eq!(chars(&made, 0).len(), "LeftRight1".len(), "{what}");
    }
}

/// The texts of a band that are too long to stand beside each other are broken
/// into lines that stay clear of one another and of the margins, on one first
/// line at the top of a page and one last line at its foot.
#[test]
fn the_texts_of_a_band_stay_clear_of_each_other() {
    let document = report("a report to head at length", 1, false);
    let words = |letter: &str, count: usize| vec![letter.repeat(4); count].join(" ");
    let [left, bottom, right, top] = MARGINS;
    let width = SIZE.0 - left - right;
    // How many words each text is of, a word being 20 points wide and a space
    // 5, and how wide each may come to be at the most: the area is 240 wide,
    // and two texts are an em, 10 points, apart.
    let table: [([usize; 3], [f64; 3]); 8] = [
        ([2, 0, 2], [45.0, 0.0, 45.0]),
        ([30, 0, 0], [width, 0.0, 0.0]),
        ([0, 30, 0], [0.0, width, 0.0]),
        // One that needs less than its half leaves the rest to the other.
        ([2, 0, 30], [45.0, 0.0, 185.0]),
        ([30, 0, 2], [185.0, 0.0, 45.0]),
        ([30, 0, 30], [115.0, 0.0, 115.0]),
        // The one in the middle stays there, the two beside it alike.
        ([1, 30, 0], [20.0, 180.0, 0.0]),
        ([30, 30, 30], [50.0, 120.0, 50.0]),
    ];
    for (counts, most) in table {
        let [a, b, c] = counts;
        let texts = band(&words("a", a), &words("b", b), &words("c", c));
        let settings = self::texts(texts.clone(), texts);
        let mut editor = document.editor();
        let laid = settings.add(&mut editor, &style()).expect("it is drawn");
        assert_eq!(laid.pages, [0], "{counts:?}");
        let made = saved(
            "a report headed at length",
            &document,
            &editor,
            WriteMode::Rewrite,
        );
        let read = chars(&made, 0);
        for header in [true, false] {
            let mut edges = Vec::new();
            for ((letter, count), most) in ["a", "b", "c"].into_iter().zip(counts).zip(most) {
                // The longest go down to 202 and up to 172.
                let of = |c: &&TextChar| c.text == letter && header == (c.origin.1 > 187.0);
                let found: Vec<&TextChar> = read.iter().filter(of).collect();
                assert_eq!(found.len(), 4 * count, "{letter} of {counts:?}");
                if count == 0 {
                    continue;
                }
                let x = |c: &&TextChar| c.origin.0;
                let from = found.iter().map(x).fold(f64::INFINITY, f64::min);
                let to = found.iter().map(x).fold(0.0, f64::max) + 5.0;
                assert!(
                    to - from <= most + 0.01,
                    "{letter} of {counts:?}: {from} to {to}"
                );
                match letter {
                    "a" => assert!((from - left).abs() < 0.01, "{counts:?}"),
                    "c" => assert!((to - (SIZE.0 - right)).abs() < 0.01, "{counts:?}"),
                    _ => {
                        let middle = left + width / 2.0;
                        assert!(((from + to) / 2.0 - middle).abs() < 0.01, "{counts:?}");
                    }
                }
                edges.push((from, to));
                // The line they share is the one nearest to the page's edge.
                let y = found.iter().map(|c| c.origin.1);
                let (shared, line) = match header {
                    true => (y.fold(0.0, f64::max), SIZE.1 - top - 8.0),
                    false => (y.fold(f64::INFINITY, f64::min), bottom + 2.0),
                };
                assert!((shared - line).abs() < 0.01, "{letter} of {counts:?}");
            }
            for beside in edges.windows(2) {
                assert!(
                    beside[0].1 + 10.0 <= beside[1].0 + 0.01,
                    "{counts:?}: {edges:?}"
                );
            }
        }
    }
}

/// A page the margins leave no room on gets neither, and is named; one that is
/// not in the set gets neither either.
#[test]
fn a_page_without_room_has_no_header() {
    let mut builder = DocumentBuilder::new();
    for height in [400.0, 100.0, 99.0, 60.0, 400.0] {
        builder.add_page(300.0, height, |_| {});
    }
    builder.add_page(63.0, 400.0, |_| {});
    let document = authored("pages of many sizes", builder.finish());
    let mut settings = texts(band("", "Top", ""), band("", "Foot", ""));
    let mut editor = document.editor();
    let laid = settings.add(&mut editor, &style()).expect("some are drawn");
    assert_eq!(
        (laid.pages, laid.without_room),
        (vec![0, 1, 4], vec![2, 3, 5])
    );
    let made = saved(
        "pages of many sizes headed",
        &document,
        &editor,
        WriteMode::Rewrite,
    );
    let said: Vec<Vec<String>> = (0..6).map(|index| lines(&made, index)).collect();
    let both = ["Top".to_owned(), "Foot".to_owned()].to_vec();
    let none = Vec::new();
    assert_eq!(
        said,
        [&both, &both, &none, &none, &both, &none].map(Clone::clone)
    );

    // No page at all is none refused.
    settings.tokens.pages = pages(6, None, Parity::All);
    let mut editor = document.editor();
    let laid = settings.add(&mut editor, &style()).expect("nothing to do");
    assert!(laid.pages.is_empty() && laid.without_room.is_empty());
    assert!(!editor.is_dirty());
}

/// The fixtures the workspace commits, and pages whose content and resources
/// are what a stamp has to work around: a state changed and left so, a save
/// and a sequence left open, one resource dictionary for all of them and none
/// of their own.
fn originals() -> Vec<(String, Document)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut all: Vec<(String, Document)> = ["simple-text", "outline-3level", "form-fields"]
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(dir.join(format!("{name}.pdf"))).expect("a fixture");
            (name.to_owned(), Document::open(bytes).expect("it opens"))
        })
        .collect();
    let page = |contents: &str, more: &str| {
        format!("<< /Type /Page /Parent 2 0 R /Contents {contents} {more} >>").into_bytes()
    };
    let awkward = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /MediaBox [0 0 300 400] \
          /Resources << /ExtGState << /G << /ca 0.5 >> >> >> >>"
            .to_vec(),
        page("7 0 R", ""),
        page("[8 0 R 9 0 R]", "/Rotate 90 /CropBox [20 20 280 380]"),
        page("[8 0 R]", "/Resources << >> /LastModified (D:20200101)"),
        page(
            "[]",
            "/PieceInfo << /Other << /LastModified (D:20200101) /Private (kept) >> >>",
        ),
        raw_stream(
            "",
            b"0.5 0 0 0.5 10 10 cm /G gs 1 0 0 rg 100 100 90 90 re f",
        ),
        raw_stream("", b"q 0 0 1 rg 40 40 90 90 re f /Span BMC BT"),
        raw_stream("", b"ET 0 1 0 RG 9 w 50 60 m 150 300 l S"),
    ]);
    let awkward = Document::open(awkward).expect("it opens");
    all.push(("awkward pages".to_owned(), awkward));
    all
}

/// **What was put on a document's pages is found again, changed where it is,
/// and taken off, which leaves every page as it was**: the same picture to the
/// byte, the same dictionary and the same content, with nothing of what was
/// drawn left in the file.
#[test]
fn update_and_removal_restore_the_render() {
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        for (name, original) in originals() {
            let count = original.page_count();
            let all: Vec<u32> = (0..count).collect();
            let settings = texts(
                band("Draft", "{file}", ""),
                band("{date}", "", "{page} of {pages} {bates}"),
            );
            let mut settings = settings;
            settings.margins = [40.0; 4];
            settings.color = Some([0.8, 0.1, 0.1]);
            settings.tokens.file = Some("a (b).pdf".to_owned());
            settings.tokens.start = Some(1);
            settings.tokens.bates = Some(BatesCounter {
                prefix: "X".to_owned(),
                start: 9_999_999_999,
                ..BatesCounter::default()
            });
            let set_in = style().with_leading(11.0);
            let mut editor = original.editor();
            let laid = settings.add(&mut editor, &set_in).expect("it is drawn");
            assert_eq!(laid.pages, all, "{name}");
            let headed = saved(&format!("{name} headed"), &original, &editor, mode);

            // It says of itself what it was made from.
            let mut editor = headed.editor();
            let [recorded] = <[_; 1]>::try_from(HeaderFooter::recorded(&editor)).expect("one");
            assert_eq!(recorded.settings, settings, "{name}");
            assert_eq!(recorded.pages, all, "{name}");
            let style_read = &recorded.style;
            assert_eq!(style_read.fonts, ["Plain"]);
            assert_eq!((style_read.size, style_read.leading), (10.0, Some(11.0)));
            assert_eq!(style_read.direction, BaseDirection::Auto);

            // Another header, and the footers it had.
            let mut other = recorded.settings.clone();
            other.header = band("", "", "Final");
            let set_in = recorded.style.with_fonts(style().fonts);
            let laid = recorded
                .replace(&mut editor, &other, &set_in)
                .expect("drawn");
            assert_eq!(laid.pages, all, "{name}");
            let updated = saved(&format!("{name} updated"), &headed, &editor, mode);
            for index in 0..count {
                let had = lines(&headed, index);
                let has = lines(&updated, index);
                let of = |lines: &[String], text: &str| {
                    lines.iter().filter(|line| line.contains(text)).count()
                };
                assert_eq!(
                    (of(&had, "Draft"), of(&had, "Final")),
                    (1, 0),
                    "{name}: {had:?}"
                );
                assert_eq!(
                    (of(&has, "Draft"), of(&has, "Final")),
                    (0, 1),
                    "{name}: {has:?}"
                );
                let but = |lines: Vec<String>| -> Vec<String> {
                    let header = ["Draft", "a (b).pdf", "Final"];
                    let below = |line: &String| !header.iter().any(|text| line.contains(text));
                    lines.into_iter().filter(below).collect()
                };
                assert_eq!(but(had), but(has), "{name}");
                // Nothing under the header moved: 40 points from the top it
                // hangs from, and 10 high.
                let (before, after) = (drawn(&headed, index), drawn(&updated, index));
                let same = before.data.iter().zip(&after.data).skip(51 * before.stride);
                assert!(same.clone().count() > 0, "{name}");
                assert!(
                    same.into_iter().all(|(a, b)| a == b),
                    "{name}, page {index}"
                );
            }

            // Taken off, nothing of it is left.
            let mut editor = updated.editor();
            let [recorded] = <[_; 1]>::try_from(HeaderFooter::recorded(&editor)).expect("one");
            assert_eq!(recorded.settings, other, "{name}");
            recorded.remove(&mut editor);
            let restored = saved(&format!("{name} restored"), &updated, &editor, mode);
            assert!(HeaderFooter::recorded(&restored.editor()).is_empty());
            for index in all {
                let what = format!("{name}, page {index}");
                same_picture(drawn(&restored, index), drawn(&original, index), &what);
                assert_eq!(
                    content(&restored, index),
                    content(&original, index),
                    "{what}"
                );
                let resources = |document: &Document| {
                    let page = tinker_pdf_cos::pages::at(document.cos(), index);
                    page.expect("the page")
                        .resources
                        .map(|resources| resources.len())
                };
                assert_eq!(resources(&restored), resources(&original), "{what}");
            }
            if mode == WriteMode::Rewrite {
                assert_eq!(objects(&restored), objects(&original), "{name}");
            }
            let theirs = having(&original, b"PieceInfo");
            assert_eq!(having(&restored, b"PieceInfo"), theirs, "{name}");
        }
    }
}

/// What a header is changed to is on the pages it says: where one was, in its
/// place under what was drawn over it since; where none was, over the page;
/// and nowhere else.
#[test]
fn an_update_moves_with_its_pages() {
    let document = report("a report to renumber", 4, false);
    let mut settings = texts(band("Old", "", ""), Band::default());
    settings.tokens.pages = pages(0, 2, Parity::All);
    let mut editor = document.editor();
    settings.add(&mut editor, &style()).expect("it is drawn");
    // Something opaque over the header of the third page.
    let mut stamps = Stamps::new(&editor).expect("it reads");
    assert!(stamps.draw(2, StampPlacement::Over, |_, page| {
        page.fill_rect(0.0, 300.0, 300.0, 100.0, 0.5);
    }));
    assert!(stamps.apply(&mut editor));
    let headed = saved(
        "a report half headed",
        &document,
        &editor,
        WriteMode::Rewrite,
    );

    let mut editor = headed.editor();
    let recorded = HeaderFooter::recorded(&editor).pop().expect("one");
    assert_eq!(recorded.pages, [0, 1, 2]);
    settings.header = band("", "", "New {page}");
    settings.footer = band("Foot", "", "");
    settings.tokens.pages = pages(1, None, Parity::All);
    let laid = recorded
        .replace(&mut editor, &settings, &style())
        .expect("drawn");
    assert_eq!(laid.pages, [1, 2, 3]);
    let updated = saved("a report headed anew", &headed, &editor, WriteMode::Rewrite);
    for (index, expected) in [
        (0, vec!["Body 0"]),
        (1, vec!["New 2", "Body 1", "Foot"]),
        (2, vec!["New 3", "Body 2", "Foot"]),
        (3, vec!["New 4", "Body 3", "Foot"]),
    ] {
        assert_eq!(lines(&updated, index), expected);
    }
    // The third page's is still under what hid it: grey, all of it.
    let picture = drawn(&updated, 2);
    for x in 0..300 {
        for y in 0..99 {
            assert_eq!(pixel(&picture, x, y), pixel(&picture, 0, 0), "{x} {y}");
        }
    }
    let recorded = HeaderFooter::recorded(&updated.editor())
        .pop()
        .expect("one");
    assert_eq!(
        (recorded.pages, recorded.settings),
        (vec![1, 2, 3], settings)
    );
}

/// Every set of headers is one of its own, whatever document its pages have
/// gone to since: found with the pages it is on there, and taken off without
/// the others.
#[test]
fn sets_are_told_apart_wherever_their_pages_go() {
    let document = report("a report headed twice", 4, false);
    let mut editor = document.editor();
    for (text, parity) in [("Odd", Parity::Odd), ("Even", Parity::Even)] {
        let mut settings = texts(band(text, "", ""), Band::default());
        settings.tokens.pages = pages(0, None, parity);
        settings.add(&mut editor, &style()).expect("it is drawn");
    }
    let headed = saved(
        "a report with two headers",
        &document,
        &editor,
        WriteMode::Rewrite,
    );

    // Each page brought in by itself brings a copy of what it says of itself.
    let other = report("another report", 1, false);
    let mut editor = other.editor();
    for index in [0, 1, 2, 3] {
        assert!(editor.import_page(headed.cos(), index, index + 1).is_some());
    }
    let merged = saved("two reports", &other, &editor, WriteMode::Rewrite);
    let mut editor = merged.editor();
    let recorded = HeaderFooter::recorded(&editor);
    let found: Vec<(&str, &[u32])> = recorded
        .iter()
        .map(|set| (set.settings.header.left.as_str(), set.pages.as_slice()))
        .collect();
    assert_eq!(found, [("Odd", &[1, 3][..]), ("Even", &[2, 4][..])]);
    let mut recorded = recorded.into_iter();
    recorded
        .next()
        .expect("the odd pages' one")
        .remove(&mut editor);
    let left = saved(
        "two reports with one header",
        &merged,
        &editor,
        WriteMode::Rewrite,
    );
    let said: Vec<Vec<String>> = (0..5).map(|index| lines(&left, index)).collect();
    let expected = [
        vec!["Body 0"],
        vec!["Body 0"],
        vec!["Even", "Body 1"],
        vec!["Body 2"],
        vec!["Even", "Body 3"],
    ];
    assert_eq!(said, expected);
}

/// A page the document names at several places has at each what stands there,
/// and an update and a removal reach all of them.
#[test]
fn a_page_at_several_places_is_numbered_at_each() {
    let said = |document: &Document| -> Vec<Vec<String>> {
        let pages = 0..document.page_count();
        pages.map(|index| lines(document, index)).collect()
    };
    let document = naming_again(&report("a report of two", 2, true), &[0, 1, 0, 0]);
    let mut settings = texts(band("{page} of {pages}", "", ""), Band::default());
    let mut editor = document.editor();
    settings.add(&mut editor, &style()).expect("it is drawn");
    let headed = saved("a report of four", &document, &editor, WriteMode::Rewrite);
    let expected = [
        ["1 of 4", "Body 0"],
        ["2 of 4", "Body 1"],
        ["3 of 4", "Body 0"],
        ["4 of 4", "Body 0"],
    ];
    assert_eq!(said(&headed), expected);
    // What the structure says of the page it says of each.
    let tree = headed.structure().expect("a tree");
    for index in 0..4 {
        let text = headed.page(index).expect("the page").text();
        let read = tree.text_for_page(index, &text);
        assert_eq!((read.orphans, read.warnings.len()), (0, 0), "{index}");
    }

    // One header that stands at several places is given up at one of them,
    // changed at another and taken off all of them.
    let again = naming_again(&headed, &[3, 1, 3, 3]);
    let mut editor = again.editor();
    let recorded = HeaderFooter::recorded(&editor).pop().expect("one");
    assert_eq!(recorded.pages, [0, 1, 2, 3]);
    settings.tokens.pages = pages(1, 2, Parity::All);
    recorded
        .clone()
        .replace(&mut editor, &settings, &style())
        .expect("it is drawn");
    let updated = saved(
        "a report of two of four",
        &again,
        &editor,
        WriteMode::Rewrite,
    );
    let expected = [
        vec!["Body 0"],
        vec!["2 of 4", "Body 1"],
        vec!["3 of 4", "Body 0"],
        vec!["Body 0"],
    ];
    assert_eq!(said(&updated), expected);

    let mut editor = again.editor();
    recorded.remove(&mut editor);
    let restored = editor.save(&WriteOptions::default());
    let restored = Document::open(restored).expect("it opens");
    for (index, page) in [(0, 0), (1, 1), (2, 0), (3, 0)] {
        assert_eq!(content(&restored, index), content(&document, page));
    }
    assert!(HeaderFooter::recorded(&restored.editor()).is_empty());
}

/// What a page and its forms carry for another producer is that producer's:
/// it is not taken for this engine's, and stands when this engine's goes.
#[test]
fn what_another_producer_records_is_kept() {
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 50 50] /LastModified (D:20200101) \
                /PieceInfo << /Other << /LastModified (D:20200101) /Private << /Set 6 0 R \
                /Part /Header >> >> >>";
    let bytes = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R \
          /Resources << /XObject << /Stamp0 5 0 R >> >> /LastModified (D:20200101) \
          /PieceInfo << /Other << /LastModified (D:20200101) /Private 6 0 R >> >> >>"
            .to_vec(),
        raw_stream("", b"/Stamp0 Do"),
        raw_stream(form, b"0 0 50 50 re f"),
        b"<< /Kind /HeaderFooter >>".to_vec(),
    ]);
    let document = Document::open(bytes).expect("it opens");
    let page = |document: &Document| {
        let at = tinker_pdf_cos::pages::at(document.cos(), 0).expect("the page");
        let dict = document.cos().get(at.reference).expect("it reads");
        dict.as_dict().expect("a dictionary").clone()
    };
    let mut editor = document.editor();
    assert!(HeaderFooter::recorded(&editor).is_empty());
    let settings = texts(band("Ours", "", ""), Band::default());
    settings.add(&mut editor, &style()).expect("it is drawn");
    let headed = saved(
        "both producers' page",
        &document,
        &editor,
        WriteMode::Incremental,
    );
    let entry = |document: &Document, key: &[u8]| {
        let page = page(document);
        let entry = page.get(document.cos().intern(key)).expect("the entry");
        written(document, entry)
    };
    for key in [&b"PieceInfo"[..], b"LastModified"] {
        assert_eq!(entry(&headed, key), entry(&document, key));
    }
    let mut editor = headed.editor();
    let recorded = HeaderFooter::recorded(&editor).pop().expect("ours");
    recorded.remove(&mut editor);
    let restored = saved(
        "the other producer's page",
        &headed,
        &editor,
        WriteMode::Incremental,
    );
    let whole = |document: &Document| written(document, &Object::Dict(page(document)));
    assert_eq!(whole(&restored), whole(&document));
}

/// Headers in a document that claims to be PDF/A leave it one, and what its
/// profile has no meaning for is refused, with nothing changed.
#[test]
fn headers_keep_an_archival_claim() {
    let archival = |part, space, profile: Vec<u8>| {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level: Some(ArchivalLevel::B),
            destination_profile: profile,
            destination_space: space,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        builder.add_page(SIZE.0, SIZE.1, |page| {
            page.fill_rect(9.0, 9.0, 9.0, 9.0, 0.5)
        });
        let made = builder.finish_archival().expect("nothing is refused");
        authored("an archival page", made)
    };
    let mut settings = texts(band("Kept", "", ""), band("", "{page}", ""));
    settings.color = Some([0.2, 0.4, 0.6]);
    for part in [ArchivalPart::One, ArchivalPart::Two] {
        let document = archival(part, DeviceSpace::Rgb, pdfa_support::srgb_like());
        let mut editor = document.editor();
        settings.add(&mut editor, &style()).expect("it is allowed");
        let made = saved(
            "an archival page headed",
            &document,
            &editor,
            WriteMode::Rewrite,
        );
        let verdict = made.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
    }
    let document = archival(
        ArchivalPart::Two,
        DeviceSpace::Gray,
        pdfa_support::grey_like(),
    );
    let mut editor = document.editor();
    let refused = settings.add(&mut editor, &style());
    assert!(
        matches!(refused, Err(PaginationError::Refused(_))),
        "{refused:?}"
    );
    assert!(!editor.is_dirty());
}

/// A text that cannot be set is refused, with nothing changed.
#[test]
fn texts_that_cannot_be_set_are_refused() {
    let document = report("a report to head wrongly", 1, false);
    let refused = |settings: &HeaderFooter, style: &TextStyle| {
        let mut editor = document.editor();
        let refusal = settings.add(&mut editor, style).expect_err("refused");
        assert!(!editor.is_dirty(), "{refusal}");
        refusal
    };
    let wrong = texts(band("fine", "", ""), band("", "Page {pgae}", ""));
    match refused(&wrong, &style()) {
        PaginationError::Token { text, error } => {
            assert_eq!((text.as_str(), error.at), ("Page {pgae}", 5));
        }
        other => panic!("{other}"),
    }
    let right = texts(band("fine", "", ""), Band::default());
    for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let mut style = style();
        style.size = size;
        let refusal = refused(&right, &style);
        assert!(
            matches!(refusal, PaginationError::Style),
            "{size}: {refusal}"
        );
    }

    // A character no font has is drawn as the font's `.notdef`, and named.
    let mut editor = document.editor();
    let settings = texts(band("né é", "", ""), Band::default());
    let laid = settings.add(&mut editor, &style()).expect("it is drawn");
    assert_eq!(laid.missing, ['é']);
}
