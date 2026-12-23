//! A document's text with its structure: [`Document::export`]
//! (`docs/design/markdown-export.md`).
//!
//! What an export must hold is stated by the document it is read from: a
//! source this engine lays out and tags itself, Markdown or XHTML, whose
//! headings, lists, tables and images are there to be read in the source, and
//! pages written here whose tags are written with them. Each is compared as an
//! outline of the whole export ([`outline`]), so a block too many or in the
//! wrong place fails as one that is missing does.

mod cbz_support;
mod epub_support;
mod written_support;

use std::fmt::Write as _;

use epub_support::{ocf_zip, OcfEntry};
use tinker_pdf::export::{ExportImage, ExportWarning, Inline};
use tinker_pdf::{
    DeclineReason, Document, Export, ExportBlock, ExportOptions, InferenceOptions, OpenOptions,
    TableWarning,
};
use tinker_pdf_cos::build::{DocumentBuilder, ImageData};
use written_support::{authored, synthesised};

/// `blocks`, one a line, what each holds under it: a heading `h1`, a paragraph
/// `p`, a list `ul` or `ol` with its first number and its items `li`, each with
/// its label and its own number where it has them, a table with its rows and
/// columns and its cells with their row, column and spans, an image with its
/// alternate text and where it is placed, a formula as LaTeX, and where each
/// page starts.
fn outline(blocks: &[ExportBlock]) -> String {
    let mut out = String::from("\n");
    put(blocks, 0, &mut out);
    out
}

fn put(blocks: &[ExportBlock], depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    for block in blocks {
        let line = match block {
            ExportBlock::PageStart { page } => format!("page {page}"),
            ExportBlock::Heading { level, content, .. } => format!("h{level} {}", text(content)),
            ExportBlock::Paragraph { content, .. } => format!("p {}", text(content)),
            ExportBlock::List {
                ordered: true,
                start,
                ..
            } => format!("ol {start}"),
            ExportBlock::List { .. } => "ul".to_string(),
            ExportBlock::Table { rows, columns, .. } => format!("table {rows}x{columns}"),
            ExportBlock::Image { image, .. } => shown(image),
            ExportBlock::Formula { formula, .. } => {
                format!("formula {}", formula.zone.latex().unwrap_or_default())
            }
            other => format!("{other:?}"),
        };
        let _ = writeln!(out, "{pad}{line}");
        match block {
            ExportBlock::List { items, .. } => {
                for item in items {
                    let label = item.label.iter().map(|label| format!(" {label}"));
                    let value = item.value.iter().map(|value| format!(" = {value}"));
                    let _ = writeln!(out, "{pad}  li{}", label.chain(value).collect::<String>());
                    put(&item.blocks, depth + 2, out);
                }
            }
            ExportBlock::Table { cells, .. } => {
                for cell in cells {
                    let kind = if cell.header { "th" } else { "td" };
                    let (at, spans) = ((cell.row, cell.column), (cell.row_span, cell.col_span));
                    let spans = match spans {
                        (1, 1) => String::new(),
                        (rows, columns) => format!(" over {rows}x{columns}"),
                    };
                    let _ = writeln!(out, "{pad}  {kind} {},{}{spans}", at.0, at.1);
                    put(&cell.blocks, depth + 2, out);
                }
            }
            _ => {}
        }
    }
}

fn text(content: &[Inline]) -> String {
    let parts = content.iter().map(|part| match part {
        Inline::Text(text) => text.clone(),
        Inline::Image(image) => format!("[{}]", shown(image)),
        Inline::Formula(formula) => format!("[{}]", formula.zone.latex().unwrap_or_default()),
        other => format!("[{other:?}]"),
    });
    parts.collect()
}

fn shown(image: &ExportImage) -> String {
    let placed = image.placements.iter();
    let placed = placed.map(|at| format!(" {}/{}/{}", at.page, at.image, at.placement));
    let alt = image.alt.as_deref().unwrap_or("-");
    format!("img {alt:?}{}", placed.collect::<String>())
}

/// An outline as a test states it, its indentation the source file's.
fn stated(outline: &str) -> String {
    let lines: Vec<&str> = outline.lines().filter(|l| !l.trim().is_empty()).collect();
    let indent = |line: &&str| line.len() - line.trim_start().len();
    let least = lines.iter().map(indent).min().unwrap_or(0);
    let lines = lines.iter().map(|line| format!("{}\n", &line[least..]));
    format!("\n{}", lines.collect::<String>())
}

/// The export of `doc`, which is the blocks `wanted` outlines and says nothing.
#[track_caller]
fn exports(doc: &Document, wanted: &str) -> Export {
    exports_with(doc, &ExportOptions::default(), wanted, &[])
}

#[track_caller]
fn exports_with(
    doc: &Document,
    options: &ExportOptions,
    wanted: &str,
    warnings: &[ExportWarning],
) -> Export {
    let export = doc.export(options);
    assert_eq!(outline(&export.blocks), stated(wanted));
    assert_eq!(export.warnings, warnings);
    export
}

fn pages(pages: std::ops::Range<u32>) -> ExportOptions {
    ExportOptions {
        pages: Some(pages),
        ..ExportOptions::default()
    }
}

/// What a tagged document draws, read as one with no tags is.
fn hidden() -> ExportOptions {
    ExportOptions {
        inference: InferenceOptions {
            hide_structure: true,
        },
        ..ExportOptions::default()
    }
}

fn markdown(source: &str, options: &OpenOptions) -> Document {
    let opened = Document::open_markdown(source.as_bytes().to_vec(), options);
    synthesised("a Markdown document", opened.expect("it is laid out"))
}

/// A book of one chapter, whose body is `body`, with an image `dot.png` it may
/// show.
fn book(style: &str, body: &str, options: &OpenOptions) -> Document {
    let container = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
        r#"<rootfiles><rootfile full-path="EPUB/content.opf" "#,
        r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
    );
    let package = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
        r#"<dc:identifier id="pub-id">urn:uuid:1f0c2c1e-0000-4000-8000-0000000057b8</dc:identifier>"#,
        r#"<dc:title>An Exported Book</dc:title><dc:language>en</dc:language>"#,
        r#"</metadata><manifest>"#,
        r#"<item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>"#,
        r#"<item id="dot" href="dot.png" media-type="image/png"/>"#,
        r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
    );
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>A Chapter</title>"#,
            r#"<style>{}</style></head><body>{}</body></html>"#
        ),
        style, body
    );
    let dot = cbz_support::rgb_png(8, 4, &cbz_support::distinct_pixels(8, 4));
    let entries = vec![
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", container.as_bytes()),
        OcfEntry::deflated("EPUB/content.opf", package.as_bytes()),
        OcfEntry::deflated("EPUB/ch1.xhtml", chapter.as_bytes()),
        OcfEntry::stored("EPUB/dot.png", &dot),
    ];
    let directory: Vec<usize> = (0..entries.len()).collect();
    let opened = Document::open_with(ocf_zip(&entries, &directory), options);
    synthesised("a book", opened.expect("it is laid out"))
}

/// A tagged file written out by hand: a page of 300 by 240 for each of
/// `pages`, which are content streams, a structure tree whose root's `/K` is
/// `tree`, and `objects`, numbered from 40.
///
/// The pages are objects 10 on, and `/F0` in them is Helvetica, `/F1` a face
/// whose letters `a` to `z` read as the ideographs from U+4E00 on and whose `|`
/// reads as U+2265, `/F2` one that sets the same ideographs down the page, two
/// bytes each, `/Im0` an image, object 30, and `/Fm0` object 40, where that is a
/// form.
fn tagged(pages: &[&str], tree: &str, objects: &[(u32, String)]) -> Document {
    let mut file: Vec<(u32, String)> = Vec::new();
    let kids = 10..10 + u32::try_from(pages.len()).expect("a few pages");
    let kids: String = kids.map(|page| format!("{page} 0 R ")).collect();
    let catalog = "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>";
    file.push((1, catalog.to_string()));
    let count = pages.len();
    file.push((
        2,
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
    ));
    let face = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica";
    file.push((3, format!("{face} >>")));
    file.push((4, format!("{face} /ToUnicode 6 0 R >>")));
    file.push((5, format!("<< /Type /StructTreeRoot /K {tree} >>")));
    let reads = "2 beginbfrange\n<61> <7A> <4E00>\n<7C> <7C> <2265>\nendbfrange\n";
    file.push((6, stream("", reads)));
    let down = "<< /Type /Font /Subtype /Type0 /BaseFont /Down /Encoding /Identity-V /ToUnicode \
                8 0 R /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Down \
                /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                /DW 1000 >>] >>";
    file.push((7, down.to_string()));
    let reads = "1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
                 1 beginbfrange\n<0061> <007A> <4E00>\nendbfrange\n";
    file.push((8, stream("", reads)));
    for (at, content) in (0u32..).zip(pages) {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 240] /Contents {} 0 R /Resources \
             << /Font << /F0 3 0 R /F1 4 0 R /F2 7 0 R >> /XObject << /Im0 30 0 R /Fm0 40 0 R >> >> >>",
            20 + at
        );
        file.push((10 + at, page));
        file.push((20 + at, stream("", content)));
    }
    let image = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray";
    file.push((30, stream(image, "x")));
    file.extend(objects.iter().cloned());
    let mut out = String::from("%PDF-1.7\n");
    for (number, body) in file {
        let _ = write!(out, "{number} 0 obj\n{body}\nendobj\n");
    }
    out.push_str("trailer\n<< /Size 400 /Root 1 0 R >>\n%%EOF\n");
    Document::open(out.into_bytes()).expect("it opens")
}

fn stream(entries: &str, data: &str) -> String {
    let length = data.len();
    format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
}

/// `text`, an operand of `TJ`, at `x`, `y` as the marked content `mcid`.
fn marked(mcid: u32, x: u32, y: u32, text: &str) -> String {
    format!("/Span << /MCID {mcid} >> BDC BT /F0 12 Tf {x} {y} Td [{text}] TJ ET EMC\n")
}

/// An element of the structure tree on the page `page`, from 0, holding `kids`,
/// with whatever else `entries` say.
fn element(kind: &str, page: u32, kids: &str, entries: &str) -> String {
    let page = page + 10;
    format!("<< /Type /StructElem /S /{kind} /Pg {page} 0 R /K [{kids}] {entries} >>")
}

/// The boxes of what `block` says: the page, the left, the bottom, the right
/// and the top of each, to the nearest unit.
fn boxes(block: &ExportBlock) -> Vec<(u32, [i64; 4])> {
    let provenance = match block {
        ExportBlock::Heading { provenance, .. }
        | ExportBlock::Paragraph { provenance, .. }
        | ExportBlock::Image { provenance, .. }
        | ExportBlock::Formula { provenance, .. } => provenance,
        other => panic!("{other:?} is drawn nowhere itself"),
    };
    assert!(!provenance.inferred(), "the tree states it");
    let round = |x: f64| x.round() as i64;
    let boxes = provenance.boxes().into_iter().map(|at| {
        let (left, bottom, right, top) = at.quad.bounds();
        (
            at.page,
            [round(left), round(bottom), round(right), round(top)],
        )
    });
    boxes.collect()
}

/// A document with no tags: a page of 612 by 420 for each of `pages`, which are
/// content streams, `/F1` in them Helvetica and `/Im` an image.
fn untagged(pages: &[String]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let image = ImageData::Gray8 {
        width: 2,
        height: 1,
        data: &[0, 255],
    };
    assert!(builder.add_image(b"Im", &image));
    for content in pages {
        builder.add_page(612.0, 420.0, |page| page.raw(content.as_bytes()));
    }
    authored("untagged pages", builder.finish())
}

/// `text` set in `/F1` at `x`, `y`.
fn set(size: f64, x: f64, y: f64, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n")
}

/// `lines` one under another, twelve points apart, from `y` down.
fn lines(x: f64, y: f64, lines: &[&str]) -> Vec<String> {
    let at = (0u32..).map(|line| y - 12.0 * f64::from(line));
    at.zip(lines)
        .map(|(y, text)| set(10.0, x, y, text))
        .collect()
}

/// The image drawn `w` by `h` with its lower left at `x`, `y`.
fn picture(x: f64, y: f64, w: f64, h: f64) -> String {
    format!("q {w} 0 0 {h} {x} {y} cm /Im Do Q\n")
}

/// Rules of half a point, each from its first point to its second.
fn rules(rules: &[[f64; 4]]) -> String {
    let rules = rules
        .iter()
        .map(|[a, b, c, d]| format!("{a} {b} m {c} {d} l S\n"));
    format!("q 0.5 w\n{}Q\n", rules.collect::<String>())
}

/// The rules of a grid with a line at each of `xs` and each of `ys`.
fn grid(xs: &[f64], ys: &[f64]) -> String {
    let (left, right) = (xs[0], xs[xs.len() - 1]);
    let (top, foot) = (ys[0], ys[ys.len() - 1]);
    let across = ys.iter().map(|y| [left, *y, right, *y]);
    let down = xs.iter().map(|x| [*x, top, *x, foot]);
    rules(&across.chain(down).collect::<Vec<_>>())
}

/// A page's furniture: its running head, and its number, `page` from 0.
fn furniture(page: usize) -> String {
    let number = (page + 1).to_string();
    set(9.0, 72.0, 390.0, "A TREATISE ON COLUMNS") + &set(9.0, 300.0, 20.0, &number)
}

const NOTES: &str = "# Release notes

A paragraph of two
lines, with *emphasis* in it.

## Changes

3. third
4. fourth
   - a bullet
   - another

     and its second paragraph
5. fifth

Between the lists.

- one
- two
  1. inner

###### The deepest
";

/// A chapter of a [`book`].
const CHAPTER: &str = concat!(
    "<h1>The <i>first</i> chapter</h1>",
    "<p>It opens here and goes on for a good few words, so that the foot of the page, ",
    "wherever that is, comes in the middle of it and its last lines are on the next: ",
    "one paragraph all the same, as its source has it, with no break at the page's ",
    "foot and none at its lines' ends either, however many of them it is set in, and ",
    "there are a dozen of those here, for the page is a small one and its letters are ",
    "not, so that what is under this heading has more of them than the first page has ",
    "room for below it.</p>",
    "<h2>Lists</h2>",
    r#"<ol type="a" start="3"><li>c<ol type="i"><li>i</li><li value="5">v</li></ol></li>"#,
    "<li><p>d</p><p>and more of it</p></li></ol>",
    "<ul><li>a bullet</li></ul>",
    "<h3>A table</h3>",
    "<table><caption>The caption</caption>",
    r#"<tr><th rowspan="2">Name</th><th colspan="2">Sizes</th></tr>"#,
    "<tr><th>small</th><th>large</th></tr>",
    "<tr><td>A <b>bold</b> one</td><td>1</td><td>2</td></tr></table>",
    r#"<p>Before it.</p><p><img src="dot.png" alt="A coloured dot"/></p>"#,
    r#"<p>In a line <img src="dot.png" alt="the same"/> of text.</p>"#,
);

/// **A tagged document exports the blocks its source states** (FT-25.3):
/// headings at their levels, a list's numbering, its start and its nesting, a
/// table's spans and its header cells, an image with its alternate text and
/// where it is placed, and a paragraph a page cuts in one piece.
#[test]
fn a_tagged_document_exports_the_blocks_its_source_states() {
    let doc = markdown(NOTES, &OpenOptions::at_page(400.0, 1000.0));
    exports(
        &doc,
        "
        page 0
        h1 Release notes
        p A paragraph of two lines, with emphasis in it.
        h2 Changes
        ol 3
          li
            p third
          li
            p fourth
            ul
              li
                p a bullet
              li
                p another
                p and its second paragraph
          li
            p fifth
        p Between the lists.
        ul
          li
            p one
          li
            p two
            ol 1
              li
                p inner
        h6 The deepest
        ",
    );

    let doc = book("", CHAPTER, &OpenOptions::at_page(300.0, 240.0));
    exports(
        &doc,
        r#"
        page 0
        h1 The first chapter
        p It opens here and goes on for a good few words, so that the foot of the page, wherever that is, comes in the middle of it and its last lines are on the next: one paragraph all the same, as its source has it, with no break at the page's foot and none at its lines' ends either, however many of them it is set in, and there are a dozen of those here, for the page is a small one and its letters are not, so that what is under this heading has more of them than the first page has room for below it.
        page 1
        h2 Lists
        ol 3
          li
            p c
            ol 1
              li
                p i
              li = 5
                p v
          li
            page 2
            p d
            p and more of it
        ul
          li
            p a bullet
        h3 A table
        p The caption
        table 3x3
          th 0,0 over 2x1
            p Name
          th 0,1 over 1x2
            p Sizes
          th 1,1
            p small
          th 1,2
            p large
          td 2,0
            page 3
            p A bold one
          td 2,1
            p 1
          td 2,2
            p 2
        p Before it.
        img "A coloured dot" 3/0/0
        p In a line [img "the same" 3/1/0] of text.
        "#,
    );
    // The pages do start there, the second in the paragraph.
    let first = doc.page(0).expect("a page").text().plain_text();
    assert!(!first.contains("room for below it."), "{first}");
    for (page, line) in [(2, "d\n"), (3, "A bold one\n")] {
        let text = doc.page(page).expect("a page").text().plain_text();
        assert!(text.starts_with(line), "page {page}: {text}");
    }
}

/// A block's lines are its text put together: a gap between two characters of
/// a line is a space however it is made, a word is whole though two elements
/// hold it, or a line's end cuts it at a hyphen, a compound cut at its own
/// keeps it, and nothing stands between two ideographs.
#[test]
fn a_block_s_lines_are_joined_into_its_text() {
    let ideographs = |mcid: u32, y: u32, text: &str| {
        format!("/Span << /MCID {mcid} >> BDC BT /F1 12 Tf 20 {y} Td ({text}) Tj ET EMC\n")
    };
    let content = [
        marked(0, 20, 220, "(two) -900 (words, a) 20 (nd)"),
        marked(1, 20, 206, "(a hyphen-)"),
        marked(2, 20, 192, "(ated word of the Franco-)"),
        marked(3, 20, 178, "(Prussian war, 1870-)"),
        marked(4, 20, 164, "(1871 - its dates -)"),
        marked(5, 20, 150, "(and an of)"),
        marked(6, 70, 150, "(fice.   Then)"),
        ideographs(7, 100, "abc"),
        ideographs(8, 86, "de"),
    ];
    let whole = "0 1 2 3 4 5";
    let word = element("Span", 0, "6", "");
    let tree = format!(
        "[{} {}]",
        element("P", 0, &format!("{whole} {word}"), ""),
        element("P", 0, "7 8", "")
    );
    let doc = tagged(&[&content.concat()], &tree, &[]);
    let export = exports(
        &doc,
        "
        page 0
        p two words, and a hyphenated word of the Franco-Prussian war, 1870-1871 - its dates - and an office. Then
        p \u{4E00}\u{4E01}\u{4E02}\u{4E03}\u{4E04}
        ",
    );
    let lines: Vec<i64> = boxes(&export.blocks[1])
        .iter()
        .map(|(_, at)| at[1])
        .collect();
    assert_eq!(lines.len(), 6, "one box a line: {lines:?}");
    assert!(
        lines.is_sorted_by(|above, below| above > below),
        "{lines:?}"
    );
}

/// A character off its line's baseline is of the word it stands against, though
/// the page has a line of its own begin there: an exponent, and a note's mark.
#[test]
fn a_raised_character_is_of_its_word() {
    let content = "/P << /MCID 0 >> BDC BT /F0 12 Tf 20 200 Td (area of 5 m) Tj \
                   /F0 8 Tf 60.7 4.5 Td (2) Tj /F0 12 Tf 4.45 -4.5 Td (, then) Tj \
                   /F0 8 Tf 30.02 4.5 Td (1) Tj /F0 12 Tf -95.17 -18.5 Td (more) Tj ET EMC\n";
    let doc = tagged(&[content], &element("P", 0, "0", ""), &[]);
    let lines = doc.page(0).expect("a page").text().plain_text();
    assert_eq!(lines, "area of 5 m\n2, then\n1\nmore\n");
    exports(
        &doc,
        "
        page 0
        p area of 5 m2, then1 more
        ",
    );
}

/// Two elements that draw on one line, turn about, each have the boxes of
/// their own characters, and none of the other's.
#[test]
fn a_block_s_boxes_hold_its_characters_and_no_other_s() {
    let content = [
        marked(0, 20, 200, "(left)"),
        marked(1, 60, 200, "(middle)"),
        marked(2, 120, 200, "(right)"),
        marked(3, 20, 186, "(under)"),
    ];
    let tree = format!(
        "[{} {}]",
        element("P", 0, "0 2 3", ""),
        element("P", 0, "1", "")
    );
    let doc = tagged(&[&content.concat()], &tree, &[]);
    let export = exports(
        &doc,
        "
        page 0
        p left right under
        p middle
        ",
    );
    let left: Vec<i64> = boxes(&export.blocks[1])
        .iter()
        .map(|(_, at)| at[0])
        .collect();
    assert_eq!(left, [20, 120, 20]);
    let [(0, middle)] = boxes(&export.blocks[2])[..] else {
        panic!("one box");
    };
    assert!(middle[0] >= 60 && middle[2] < 120, "{middle:?}");
}

/// A text an element or a property list states is the block's in place of the
/// glyphs it stands for (14.9.4), where they stand, and is one with what is
/// drawn against it.
#[test]
fn a_stated_text_stands_where_its_glyphs_do() {
    let listed = "/Span << /MCID 4 /ActualText (listed) >> BDC \
                  BT /F0 12 Tf 20 160 Td (glyphs) Tj ET EMC\n\
                  /Span << /MCID 5 /ActualText ( and drawn as lines) >> BDC \
                  20 150 m 60 150 l S EMC\n";
    let content = [
        marked(0, 20, 200, "(the o)"),
        marked(1, 47, 200, "(***)"),
        marked(2, 61, 200, "(ce of)"),
        marked(3, 20, 186, "(XY)"),
        listed.to_string(),
    ];
    let one = element("Span", 0, "1", "/ActualText (ffi)");
    let two = element("Span", 0, "3", "/ActualText ( the two words)");
    let tree = format!(
        "[{} {} {}]",
        element("P", 0, &format!("0 {one} 2 {two}"), ""),
        element("P", 0, "4 5", ""),
        element("P", 0, "", "/ActualText (Said and not drawn)")
    );
    let doc = tagged(&[&content.concat()], &tree, &[]);
    let export = exports(
        &doc,
        "
        page 0
        p the office of the two words
        p listed and drawn as lines
        p Said and not drawn
        ",
    );
    assert_eq!(boxes(&export.blocks[1]).len(), 2, "a box a line");
    assert_eq!(
        boxes(&export.blocks[2]).len(),
        1,
        "what lines draw has none"
    );
    assert_eq!(boxes(&export.blocks[3]), [], "and what nothing draws");
}

/// What the page or the tree says is no part of its text is left out: an
/// artifact, and what is in an `Artifact` or a `Private` element. What is
/// neither, and in no element, is left out too and counted, and a page the
/// tree says nothing of has its text all the same, named.
#[test]
fn what_no_element_claims_is_named() {
    let first = [
        "/Artifact BMC BT /F0 9 Tf 20 225 Td (A running head) Tj ET EMC\n".to_string(),
        marked(0, 20, 200, "(The body.)"),
        marked(1, 20, 180, "(An artifact by its element.)"),
        marked(2, 20, 160, "(Its producer's own.)"),
        "BT /F0 12 Tf 20 140 Td (In no) Tj ET\n".to_string(),
        marked(9, 20, 120, "(element.)"),
        "q 10 0 0 10 200 100 cm /Im0 Do Q\n".to_string(),
        "/Artifact BMC q 10 0 0 10 220 100 cm /Im0 Do Q EMC\n".to_string(),
    ];
    let second = "BT /F0 12 Tf 20 200 Td (A page with) Tj 0 -14 Td (no tags) Tj \
                  0 -60 Td (at all) Tj ET\n";
    let tree = format!(
        "[{} {} {}]",
        element("P", 0, "0", ""),
        element("Artifact", 0, "1", ""),
        element("Private", 0, "2", ""),
    );
    let doc = tagged(&[&first.concat(), second, "0 0 9 9 re f"], &tree, &[]);
    let doc = doc.export(&ExportOptions::default());
    assert_eq!(
        outline(&doc.blocks),
        stated(
            "
            page 0
            p The body.
            page 1
            p A page with no tags
            p at all
            page 2
            "
        )
    );
    let unclaimed = ExportWarning::Unclaimed {
        page: 0,
        characters: "Innoelement.".len(),
        images: 1,
    };
    assert_eq!(
        doc.warnings,
        [unclaimed, ExportWarning::Untagged { page: 1 }]
    );
}

/// An `H` is a heading of one more than the `Sect`s that hold it (14.8.4.3.2),
/// and a heading's text is one line whatever its parts are; a `Title` is no
/// heading, for it is the document's and heads no part of it.
#[test]
fn a_heading_has_its_level_from_its_type_or_its_sections() {
    let content: String = (0..9)
        .map(|at| marked(at, 20, 220 - 20 * at, &format!("(text {at})")))
        .collect();
    let part = element("P", 0, "5", "");
    let deep = (0..7).fold(element("H", 0, "4", ""), |inner, _| {
        element("Sect", 0, &inner, "")
    });
    let section = format!(
        "{} {} {}",
        element("H", 0, "2", ""),
        element("P", 0, "3", ""),
        deep
    );
    let tree = format!(
        "[{} {} {} {} {} {}]",
        element("Title", 0, "0", ""),
        element("H", 0, "1", ""),
        element("Sect", 0, &section, ""),
        element("H2", 0, &format!("{part} 6"), ""),
        element("H9", 0, "7", ""),
        element("Chapter", 0, "8", ""),
    );
    exports(
        &tagged(&[&content], &tree, &[]),
        "
        page 0
        p text 0
        h1 text 1
        h2 text 2
        p text 3
        h6 text 4
        h2 text 5 text 6
        h6 text 7
        p text 8
        ",
    );
}

/// A list is numbered where its `/ListNumbering` says so (14.8.5.5), and where
/// it says nothing, where its first label reads as a number, from that number;
/// what stands in it and in no item is of the item before it.
#[test]
fn a_list_s_labels_say_how_it_is_numbered() {
    let item = |label: u32, body: &str, entries: &str| {
        let label = element("Lbl", 0, &label.to_string(), "");
        element("LI", 0, &format!("{label} {body}"), entries)
    };
    let body = |mcid: u32| element("LBody", 0, &mcid.to_string(), "");
    let content = |labels: [&str; 4]| -> String {
        let lines = (0u32..).zip(labels).map(|(at, label)| {
            let y = 200 - 20 * at;
            let label = marked(2 * at, 20, y, &format!("({label})"));
            label + &marked(2 * at + 1, 60, y, &format!("(item {at})"))
        });
        lines.collect()
    };
    let list = |entries: &str| {
        let items = [
            item(0, &body(1), ""),
            item(2, &body(3), ""),
            element("L", 0, &item(4, &body(5), ""), ""),
            item(6, &body(7), ""),
        ];
        element("L", 0, &items.join(" "), entries)
    };
    let exported = |labels: [&str; 4], entries: &str| {
        let doc = tagged(&[&content(labels)], &list(entries), &[]);
        let export = doc.export(&ExportOptions::default());
        assert_eq!(export.warnings, []);
        outline(&export.blocks)
    };

    assert_eq!(
        exported(["3.", "4.", "\\267", "6."], ""),
        stated(
            "
            page 0
            ol 3
              li 3.
                p item 0
              li 4.
                p item 1
                ul
                  li \u{2022}
                    p item 2
              li 6. = 6
                p item 3
            "
        )
    );
    // Its numbering read as it is stated to be, and as it is not.
    let bulleted = exported(
        ["1.", "2.", "(a)", "3."],
        "/A << /O /List /ListNumbering /None >>",
    );
    assert!(bulleted.contains("\nul\n  li 1.\n"), "{bulleted}");
    assert!(
        bulleted.contains("\n    ol 1\n      li (a)\n"),
        "{bulleted}"
    );
    let roman = exported(
        ["v.", "vi.", "-", "vii."],
        "/A << /O /List /ListNumbering /LowerRoman >>",
    );
    assert!(roman.contains("\nol 5\n  li v.\n"), "{roman}");
    assert!(!roman.contains('='), "{roman}");
    let ordered = exported(
        ["Step", "Step", "-", "Step"],
        "/A [<< /O /List /ListNumbering /Ordered >> << /O /HTML-4.01 /start 7 >>]",
    );
    assert!(ordered.contains("\nol 7\n  li Step\n"), "{ordered}");
}

/// An image is the figure's whose marked content draws it, or that holds the
/// image itself (14.7.4.3), and each drawing of it is shown once; a figure that
/// draws no image is one all the same, and named, and what it says as text comes
/// after it, but where a text it states stands for that.
#[test]
fn a_figure_is_the_images_it_claims() {
    let drawn = |mcid: u32, x: u32| {
        format!("/Figure << /MCID {mcid} >> BDC q 10 0 0 10 {x} 200 cm /Im0 Do Q EMC\n")
    };
    let whole = "<< /Type /OBJR /Obj 30 0 R >>";
    let first = [
        drawn(0, 20),
        drawn(1, 40),
        "/Figure << /MCID 2 /Alt (By its property list) >> BDC \
         q 10 0 0 10 60 200 cm /Im0 Do Q EMC\n"
            .to_string(),
        "/Figure << /MCID 3 >> BDC 0 0 m 9 9 l S EMC\n".to_string(),
        marked(4, 20, 150, "(An axis)"),
        marked(5, 20, 130, "(Figure 1)"),
        marked(10, 20, 90, "(XII)"),
        marked(6, 20, 110, "(See)"),
        drawn(7, 80),
        marked(8, 90, 110, "(there.)"),
        drawn(9, 100),
    ];
    let second = "q 10 0 0 10 20 200 cm /Im0 Do Q q 10 0 0 10 40 200 cm /Im0 Do Q\n";
    let caption = element("Caption", 0, "5", "");
    let small = element("Figure", 0, "7", "/Alt (a dot)");
    let tree = format!(
        "[{} {} {} {} {} {} {} {}]",
        element("Figure", 0, "0 1", "/Alt (Two dots) /ActualText (..)"),
        element("Figure", 0, "2", "/ActualText (A dot)"),
        element("Figure", 0, &format!("3 4 {caption}"), "/Alt (A chart)"),
        element("Figure", 0, "10", "/ActualText (A clock)"),
        element("P", 0, &format!("6 {small} 8"), ""),
        element("Figure", 1, whole, "/Alt (Held whole)"),
        element("Figure", 1, whole, "/Alt (Held again)"),
        element("P", 0, "9", ""),
    );
    let doc = tagged(&[&first.concat(), second], &tree, &[]);
    let export = exports_with(
        &doc,
        &ExportOptions::default(),
        r#"
        page 0
        img "Two dots" 0/0/0 0/0/1
        img "By its property list" 0/0/2
        img "A chart"
        p An axis
        p Figure 1
        img "A clock"
        p See [img "a dot" 0/0/3] there.
        page 1
        img "Held whole" 1/0/0 1/0/1
        img "Held again"
        img "-" 0/0/4
        "#,
        &[
            ExportWarning::FigureUnplaced { page: 0 },
            ExportWarning::FigureUnplaced { page: 0 },
            ExportWarning::FigureUnplaced { page: 1 },
        ],
    );
    let two = boxes(&export.blocks[1]);
    assert_eq!(two, [(0, [20, 200, 30, 210]), (0, [40, 200, 50, 210])]);
    assert_eq!(boxes(&export.blocks[3]), [], "a chart's box is not known");
}

/// The ink of a glyph is no image of the page's, though its procedure draws one
/// (9.6.5), and neither is one a layer hides (8.11.3.3); one a content stream
/// draws inside a text object, where none belongs, is.
#[test]
fn a_glyph_s_ink_and_a_hidden_image_are_no_images() {
    let catalog = "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R \
                   /OCProperties << /OCGs [41 0 R] /D << /OFF [41 0 R] >> >> >>";
    let bitmaps = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
                   /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 98 \
                   /Widths [500 500] /Encoding << /Differences [97 /a /b] >> \
                   /CharProcs << /a 42 0 R /b 42 0 R >> >>";
    let glyph = "500 0 0 0 400 400 d1 q 200 0 0 400 0 0 cm BI /W 1 /H 1 /IM true ID x EI Q \
                 q 200 0 0 400 200 0 cm BI /W 1 /H 1 /IM true ID x EI Q";
    let hidden = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                  /ColorSpace /DeviceGray /OC 41 0 R";
    let objects = [
        (1, catalog.to_string()),
        (4, bitmaps.to_string()),
        (40, stream(hidden, "x")),
        (41, "<< /Type /OCG /Name (Hidden) >>".to_string()),
        (42, stream("", glyph)),
    ];
    let page = "BT /F1 12 Tf 20 200 Td \
                /Figure << /MCID 0 >> BDC q 10 0 0 10 80 200 cm /Im0 Do Q EMC \
                /P << /MCID 1 >> BDC (ab) Tj EMC ET\n\
                /Figure << /MCID 2 >> BDC q 10 0 0 10 60 200 cm /Fm0 Do Q EMC\n\
                q 10 0 0 10 60 100 cm /Fm0 Do Q BT /F1 12 Tf 20 100 Td (a) Tj ET";
    let tree = format!(
        "[{} {} {}]",
        element("Figure", 0, "0", "/Alt (Shown)"),
        element("P", 0, "1", ""),
        element("Figure", 0, "2", "/Alt (Hidden)"),
    );
    let doc = tagged(&[page], &tree, &objects);
    let listed = doc.page(0).expect("a page").images();
    let drawn: usize = listed.iter().map(|image| image.placements.len()).sum();
    assert_eq!(drawn, 1 + 6 + 2, "every drawing is listed");
    exports_with(
        &doc,
        &ExportOptions::default(),
        r#"
        page 0
        img "Shown" 0/0/0
        p ab
        img "Hidden"
        "#,
        &[
            ExportWarning::Unclaimed {
                page: 0,
                characters: 1,
                images: 0,
            },
            ExportWarning::FigureUnplaced { page: 0 },
        ],
    );
}

/// Marked content is an element's where the stream it is numbered in is: a
/// form's own, and the appearance of an annotation (14.7.4.2).
#[test]
fn marked_content_in_a_form_or_an_appearance_is_its_element_s() {
    let shows = |text: &str| format!("/P << /MCID 0 >> BDC BT /F0 10 Tf 2 5 Td ({text}) Tj ET EMC");
    let form = |text: &str| {
        let resources = "/Resources << /Font << /F0 3 0 R >> >>";
        let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 80 20] {resources}");
        stream(&entries, &shows(text))
    };
    let note = "<< /Type /Annot /Subtype /FreeText /Rect [10 30 90 50] /Contents (a note) \
                /DA (/F0 10 Tf 0 g) /AP << /N 42 0 R >> >>";
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 240] /Contents 20 0 R \
                /Annots [41 0 R] /Resources << /Font << /F0 3 0 R >> /XObject << /Fm0 40 0 R >> >> >>";
    let objects = [
        (10, page.to_string()),
        (40, form("a form")),
        (41, note.to_string()),
        (42, form("a note")),
    ];
    let content = marked(0, 20, 200, "(the page)") + "/Fm0 Do\n";
    let owned = "<< /Type /MCR /MCID 0 /Stm 42 0 R /StmOwn 41 0 R >>";
    let formed = "<< /Type /MCR /MCID 0 /Stm 40 0 R >>";
    let tree = format!(
        "[{} {} {}]",
        element("P", 0, owned, ""),
        element("P", 0, formed, ""),
        element("P", 0, "0", ""),
    );
    let export = exports(
        &tagged(&[&content], &tree, &objects),
        "
        page 0
        p a note
        p a form
        p the page
        ",
    );
    let (_, [left, bottom, right, top]) = boxes(&export.blocks[1])[0];
    assert!(left >= 10 && bottom >= 30 && right <= 90 && top <= 50);
}

/// A note stands in a text and is no part of it (14.8.4.7.3): it comes after.
/// So does what stands in a table's row and in no cell.
#[test]
fn a_note_comes_after_the_text_it_stands_in() {
    let content = [
        marked(0, 20, 200, "(A claim)"),
        marked(1, 80, 200, "(1)"),
        marked(2, 20, 40, "(1 Its source.)"),
        marked(3, 90, 200, "( and more.)"),
        marked(4, 20, 180, "(cell)"),
        marked(5, 90, 180, "(beside)"),
    ];
    let mark = element("Lbl", 0, "1", "");
    let note = element("Note", 0, "2", "");
    let row = element("TR", 0, &format!("{} 5", element("TD", 0, "4", "")), "");
    let tree = format!(
        "[{} {}]",
        element("P", 0, &format!("0 {mark} {note} 3"), ""),
        element("Table", 0, &row, ""),
    );
    exports(
        &tagged(&[&content.concat()], &tree, &[]),
        "
        page 0
        p A claim 1 and more.
        p 1 Its source.
        table 1x1
          td 0,0
            p cell
        p beside
        ",
    );
}

/// A table whose spans do not make a grid is exported as it is stated, and
/// what does not add up is named.
#[test]
fn a_table_that_does_not_add_up_is_exported_as_stated() {
    let content: String = (0..3)
        .map(|at| marked(at, 20 + 60 * at, 200, &format!("(cell {at})")))
        .collect();
    let cell = |mcid: u32, entries: &str| element("TD", 0, &mcid.to_string(), entries);
    let rows = [
        element("TR", 0, &cell(0, "/A << /O /Table /RowSpan 3 >>"), ""),
        element("TR", 0, &format!("{} {}", cell(1, ""), cell(2, "")), ""),
    ];
    let tree = element("Table", 0, &rows.join(" "), "");
    let doc = tagged(&[&content], &tree, &[]);
    let stated_by_the_tree = doc.page(0).expect("a page").stated_tables();
    let warnings: Vec<ExportWarning> = stated_by_the_tree[0]
        .warnings
        .iter()
        .map(|warning| ExportWarning::Table {
            page: 0,
            warning: warning.clone(),
        })
        .collect();
    let named = |warning: &ExportWarning| {
        matches!(
            warning,
            ExportWarning::Table {
                warning: TableWarning::SpanInconsistent { .. } | TableWarning::RaggedRows { .. },
                ..
            }
        )
    };
    assert!(warnings.iter().any(named), "{warnings:?}");
    exports_with(
        &doc,
        &ExportOptions::default(),
        "
        page 0
        table 2x3
          td 0,0 over 3x1
            p cell 0
          td 1,1
            p cell 1
          td 1,2
            p cell 2
        ",
        &warnings,
    );
}

/// An export of some pages has what they draw and nothing of any other: the
/// part of a paragraph, a list's items from the number the list has got to, a
/// table's rows, their spans cut where the pages are. Each page starts where
/// its first block does, inside a list or a cell too.
#[test]
fn an_export_of_some_pages_has_what_they_draw() {
    let lines = |labels: &[&str]| -> String {
        let lines = (0u32..).zip(labels);
        let lines = lines.map(|(at, text)| marked(at, 20, 200 - 20 * at, &format!("({text})")));
        lines.collect()
    };
    let contents = [
        lines(&["It starts", "one", "a", "b"]),
        lines(&["and ends.", "two", "three", "c", "d"]),
        lines(&["four", "e", "f"]),
    ];
    // Each `(page, mcid)` as the reference to it.
    let at = |page: u32, mcid: u32| format!("<< /Type /MCR /Pg {} 0 R /MCID {mcid} >>", page + 10);
    let holds = |kind: &str, kids: &str, entries: &str| {
        format!("<< /Type /StructElem /S /{kind} /K [{kids}] {entries} >>")
    };
    let items = [(0, 1), (1, 1), (1, 2), (2, 0)]
        .map(|(page, mcid)| holds("LI", &holds("LBody", &at(page, mcid), ""), ""));
    let cell = |page: u32, mcid: u32, entries: &str| holds("TD", &at(page, mcid), entries);
    let rows = [
        cell(0, 2, "/A << /O /Table /RowSpan 3 >>") + &cell(0, 3, ""),
        cell(1, 3, ""),
        cell(1, 4, ""),
        cell(2, 1, "") + &cell(2, 2, ""),
    ]
    .map(|cells| holds("TR", &cells, ""));
    let tree = format!(
        "[{} {} {}]",
        holds("P", &(at(0, 0) + &at(1, 0)), ""),
        holds(
            "L",
            &items.concat(),
            "/A << /O /List /ListNumbering /Decimal >>"
        ),
        holds("Table", &rows.concat(), ""),
    );
    let contents = [&contents[0][..], &contents[1], &contents[2]];
    let doc = tagged(&contents, &tree, &[]);
    exports(
        &doc,
        "
        page 0
        p It starts and ends.
        ol 1
          li
            p one
          li
            page 1
            p two
          li
            p three
          li
            page 2
            p four
        table 4x2
          td 0,0 over 3x1
            p a
          td 0,1
            p b
          td 1,1
            p c
          td 2,1
            p d
          td 3,0
            p e
          td 3,1
            p f
        ",
    );
    exports_with(
        &doc,
        &pages(1..2),
        "
        page 1
        p and ends.
        ol 2
          li
            p two
          li
            p three
        table 2x2
          td 0,0 over 2x1
          td 0,1
            p c
          td 1,1
            p d
        ",
        &[],
    );
    exports_with(
        &doc,
        &pages(2..9),
        "
        page 2
        ol 4
          li
            p four
        table 1x2
          td 0,0
            p e
          td 0,1
            p f
        ",
        &[],
    );
    exports_with(&doc, &pages(7..9), "", &[]);
}

/// A formula is one part of the text, in its place, with what [`Page::math`]
/// reads of it; one whose characters two cells have is those characters, for
/// the document says that they are apart, and is named.
///
/// [`Page::math`]: tinker_pdf::Page::math
#[test]
fn a_formula_is_exported_whole_or_as_its_characters() {
    let source = "The sum <math><mi>a</mi><mo>+</mo><msup><mi>b</mi><mn>2</mn></msup></math> \
                  is small.\n\n\
                  <math display=\"block\"><mfrac><mn>1</mn><mi>x</mi></mfrac></math>\n";
    let doc = markdown(source, &OpenOptions::at_page(400.0, 300.0));
    let export = exports(
        &doc,
        r"
        page 0
        p The sum [\( a + b^{2} \)] is small.
        formula \[ \frac{1}{x} \]
        ",
    );
    let ExportBlock::Formula {
        formula,
        provenance,
    } = &export.blocks[2]
    else {
        panic!("a formula");
    };
    assert!(formula.zone.display);
    let [at] = provenance.boxes()[..] else {
        panic!("one box");
    };
    assert_eq!((at.page, at.quad), (0, formula.zone.quad));

    // On one line, and inferred from the sign no prose has.
    let sign = "/Span << /MCID 1 >> BDC BT /F0 12 Tf 40 200 Td (x ) Tj \
                /F1 12 Tf (|) Tj /F0 12 Tf ( 1) Tj ET EMC\n";
    let content = [
        marked(0, 20, 200, "(So )"),
        sign.to_string(),
        marked(2, 62, 200, "( + 2)"),
    ];
    let whole = element("P", 0, "0 1 2", "");
    let doc = tagged(&[&content.concat()], &whole, &[]);
    exports(
        &doc,
        r"
        page 0
        p So [\( \mathrm{x} \geq 1 + 2 \)]
        ",
    );
    let cells = [element("TD", 0, "0 1", ""), element("TD", 0, "2", "")];
    let row = element("TR", 0, &cells.concat(), "");
    let doc = tagged(&[&content.concat()], &element("Table", 0, &row, ""), &[]);
    exports_with(
        &doc,
        &ExportOptions::default(),
        "
        page 0
        table 1x2
          td 0,0
            p So x \u{2265} 1
          td 0,1
            p + 2
        ",
        &[ExportWarning::FormulaUnread { page: 0 }],
    );
}

/// **An untagged page exports its body, its tables and its images without its
/// furniture** (FT-25.4): the text in the order it is read, a column after the
/// other, whichever order the page draws it in; the notes after the body; each
/// ruled table whole, and each image where it stands, in a line, in a cell or
/// alone; and no running head and no page number.
#[test]
fn an_untagged_page_exports_its_body_tables_and_images_without_its_furniture() {
    let left = [
        lines(
            72.0,
            340.0,
            &[
                "The first paragraph of the left column",
                "is set in four lines, of which the last",
                "is the shortest, as the last of them",
                "often is.",
            ],
        ),
        lines(
            72.0,
            276.0,
            &[
                "The second paragraph goes on for a line",
                "or two and a little more, and then there",
                "is a mark that sends whoever reads it to",
                "a note",
            ],
        ),
    ]
    .concat();
    let right = [
        lines(
            324.0,
            340.0,
            &[
                "The right column is read after the left",
                "one, though the page draws them turn",
                "about, a line of each, and is as long",
                "as it, or nearly.",
            ],
        ),
        lines(
            324.0,
            264.0,
            &[
                "What is under the picture is read after",
                "the picture, and what is over it before",
                "it, as they stand.",
            ],
        ),
    ]
    .concat();
    let mut turns = String::new();
    for (at, line) in left.iter().enumerate() {
        turns.push_str(line);
        turns.extend(right.get(at).cloned());
    }
    let first = [
        furniture(0),
        rules(&[[72.0, 222.0, 172.0, 222.0]]),
        "BT 72 208 Td /F1 5 Tf 3 Ts (1) Tj 0 Ts /F1 8 Tf ( The note, read after the body.) Tj ET\n"
            .to_string(),
        turns,
        "BT /F1 6 Tf 4 Ts 99.8 240 Td (1) Tj ET\n".to_string(),
        picture(344.0, 280.0, 80.0, 18.0),
    ];
    let second = [
        furniture(1),
        lines(72.0, 340.0, &["A table follows with its header shaded."]).concat(),
        "q 0.8 g 72 280 300 40 re f Q\n".to_string(),
        rules(&[
            [72.0, 320.0, 372.0, 320.0],
            [172.0, 300.0, 372.0, 300.0],
            [72.0, 280.0, 372.0, 280.0],
            [72.0, 250.0, 372.0, 250.0],
            [72.0, 230.0, 372.0, 230.0],
            [72.0, 320.0, 72.0, 230.0],
            [172.0, 320.0, 172.0, 230.0],
            [272.0, 300.0, 272.0, 230.0],
            [372.0, 320.0, 372.0, 230.0],
        ]),
        set(10.0, 76.0, 306.0, "Name"),
        set(10.0, 176.0, 306.0, "Sizes"),
        set(10.0, 176.0, 286.0, "small"),
        set(10.0, 276.0, 286.0, "large"),
        set(10.0, 76.0, 260.0, "a dot"),
        picture(180.0, 255.0, 40.0, 20.0),
        set(10.0, 276.0, 260.0, "8 by 4"),
        set(10.0, 76.0, 236.0, "a bar"),
        set(10.0, 176.0, 236.0, "2"),
        set(10.0, 276.0, 236.0, "4"),
        set(10.0, 72.0, 200.0, "An icon"),
        picture(110.0, 199.0, 9.0, 9.0),
        set(10.0, 122.0, 200.0, "stands in this line, and the"),
        set(10.0, 72.0, 188.0, "paragraph goes on to the next."),
        picture(72.0, 110.0, 100.0, 50.0),
        set(10.0, 72.0, 80.0, "The last of the page."),
    ];
    let row = |at: u32| {
        let y = 306.0 - 20.0 * f64::from(at);
        let cell = |x: f64, name: &str| set(10.0, x, y, &format!("{name} {at}"));
        [cell(76.0, "one"), cell(176.0, "two"), cell(276.0, "three")].concat()
    };
    let third = [
        furniture(2),
        set(10.0, 72.0, 340.0, "Mostly a table."),
        grid(&[72.0, 172.0, 272.0, 372.0], &[320.0, 300.0, 280.0, 260.0]),
        row(0) + &row(1) + &row(2),
    ];
    let doc = untagged(&[
        first.concat(),
        second.concat(),
        third.concat(),
        furniture(3) + &set(10.0, 72.0, 340.0, "The end."),
    ]);
    let export = exports(
        &doc,
        r#"
        page 0
        p The first paragraph of the left column is set in four lines, of which the last is the shortest, as the last of them often is.
        p The second paragraph goes on for a line or two and a little more, and then there is a mark that sends whoever reads it to a note1
        p The right column is read after the left one, though the page draws them turn about, a line of each, and is as long as it, or nearly.
        img "-" 0/0/0
        p What is under the picture is read after the picture, and what is over it before it, as they stand.
        p 1 The note, read after the body.
        page 1
        p A table follows with its header shaded.
        table 4x3
          th 0,0 over 2x1
            p Name
          th 0,1 over 1x2
            p Sizes
          th 1,1
            p small
          th 1,2
            p large
          td 2,0
            p a dot
          td 2,1
            img "-" 1/0/0
          td 2,2
            p 8 by 4
          td 3,0
            p a bar
          td 3,1
            p 2
          td 3,2
            p 4
        p An icon [img "-" 1/0/1] stands in this line, and the paragraph goes on to the next.
        img "-" 1/0/2
        p The last of the page.
        page 2
        p Mostly a table.
        table 3x3
          td 0,0
            p one 0
          td 0,1
            p two 0
          td 0,2
            p three 0
          td 1,0
            p one 1
          td 1,1
            p two 1
          td 1,2
            p three 1
          td 2,0
            p one 2
          td 2,1
            p two 2
          td 2,2
            p three 2
        page 3
        p The end.
        "#,
    );
    assert_inferred(&export.blocks);

    // What a tagged document draws, with its tree hidden.
    let doc = markdown(NOTES, &OpenOptions::at_page(400.0, 1000.0));
    let export = exports_with(
        &doc,
        &hidden(),
        "
        page 0
        p Release notes
        p A paragraph of two lines, with emphasis in it.
        p Changes
        p third fourth a bullet another and its second paragraph fifth Between the lists. one two inner
        p The deepest
        ",
        &[],
    );
    assert_inferred(&export.blocks);
    let style = "table { border-collapse: collapse } th, td { border: 1px solid black; \
                 padding: 2px } th { background: #ccc }";
    let doc = book(style, CHAPTER, &OpenOptions::at_page(300.0, 240.0));
    let (tagged, untagged) = (doc.export(&ExportOptions::default()), doc.export(&hidden()));
    assert_eq!(untagged.warnings, []);
    assert_inferred(&untagged.blocks);
    let tables = [&tagged, &untagged].map(|export| {
        let tables = export.blocks.iter();
        let tables = tables.filter(|block| matches!(block, ExportBlock::Table { .. }));
        outline(&tables.cloned().collect::<Vec<_>>())
    });
    assert_eq!(tables[0].matches("th ").count(), 4, "{}", tables[0]);
    assert_eq!(tables[0], tables[1]);
    let read = outline(&untagged.blocks);
    let after = stated(
        r#"
        p Before it.
        img "-" 3/0/0
        p In a line [img "-" 3/1/0] of text.
        "#,
    );
    assert!(read.ends_with(&after[1..]), "{read}");
    assert_eq!(read.matches("img ").count(), 2, "{read}");
}

/// Every block of `blocks`, and what each holds, says that it was inferred.
#[track_caller]
fn assert_inferred(blocks: &[ExportBlock]) {
    for block in blocks {
        let inferred = match block {
            ExportBlock::PageStart { .. } => true,
            ExportBlock::Heading { provenance, .. }
            | ExportBlock::Paragraph { provenance, .. }
            | ExportBlock::Image { provenance, .. }
            | ExportBlock::Formula { provenance, .. } => {
                assert_ne!(provenance.boxes(), [], "{block:?}");
                provenance.inferred()
            }
            ExportBlock::List {
                inferred, items, ..
            } => {
                items.iter().for_each(|item| assert_inferred(&item.blocks));
                *inferred
            }
            ExportBlock::Table {
                inferred, cells, ..
            } => {
                cells.iter().for_each(|cell| assert_inferred(&cell.blocks));
                *inferred
            }
            other => panic!("{other:?}"),
        };
        assert!(inferred, "{block:?}");
    }
}

/// A table is one block whatever pages it is drawn on, without the header each
/// repeats, and a cell holds what is drawn in it: a table of its own, an image
/// beside its text or between two lines of it.
#[test]
fn a_ruled_table_is_whole_and_its_cells_hold_what_is_drawn_in_them() {
    let xs = [72.0, 272.0, 472.0];
    let header = |y: f64| {
        let shade = format!("q 0.8 g 72 {} 400 20 re f Q\n", y - 20.0);
        let text = set(10.0, 76.0, y - 14.0, "Name") + &set(10.0, 276.0, y - 14.0, "What it is");
        shade + &text
    };
    let first = [
        lines(72.0, 380.0, &["The table goes on overleaf."]).concat(),
        header(140.0),
        grid(&xs, &[140.0, 120.0, 100.0, 40.0]),
        set(10.0, 76.0, 106.0, "plain"),
        set(10.0, 276.0, 106.0, "text"),
        set(10.0, 76.0, 86.0, "nested"),
        set(10.0, 276.0, 88.0, "before"),
        grid(&[280.0, 330.0, 380.0], &[82.0, 68.0, 54.0]),
        set(8.0, 284.0, 72.0, "a"),
        set(8.0, 334.0, 72.0, "b"),
        set(8.0, 284.0, 58.0, "c"),
        set(8.0, 334.0, 58.0, "d"),
        set(10.0, 276.0, 43.0, "after"),
    ];
    let second = [
        header(400.0),
        grid(&xs, &[400.0, 380.0, 320.0, 260.0]),
        set(10.0, 76.0, 366.0, "pictured"),
        set(10.0, 276.0, 366.0, "over it"),
        picture(280.0, 344.0, 60.0, 14.0),
        set(10.0, 276.0, 330.0, "under it"),
        set(10.0, 76.0, 306.0, "a picture alone"),
        picture(280.0, 270.0, 60.0, 40.0),
        set(10.0, 72.0, 230.0, "After the table."),
    ];
    let doc = untagged(&[first.concat(), second.concat()]);
    exports(
        &doc,
        r#"
        page 0
        p The table goes on overleaf.
        table 5x2
          th 0,0
            p Name
          th 0,1
            p What it is
          td 1,0
            p plain
          td 1,1
            p text
          td 2,0
            p nested
          td 2,1
            p before
            table 2x2
              td 0,0
                p a
              td 0,1
                p b
              td 1,0
                p c
              td 1,1
                p d
            p after
          td 3,0
            page 1
            p pictured
          td 3,1
            p over it
            img "-" 1/0/0
            p under it
          td 4,0
            p a picture alone
          td 4,1
            img "-" 1/0/1
        p After the table.
        "#,
    );
    // Of the second page alone the table is what is drawn there, its header
    // with it.
    exports_with(
        &doc,
        &pages(1..2),
        r#"
        page 1
        table 3x2
          th 0,0
            p Name
          th 0,1
            p What it is
          td 1,0
            p pictured
          td 1,1
            p over it
            img "-" 1/0/0
            p under it
          td 2,0
            p a picture alone
          td 2,1
            img "-" 1/0/1
        p After the table.
        "#,
        &[],
    );

    // Ruled boxes that hold no text are no table, and one that holds none of the
    // page's own is one where something else stands in it.
    let content = [
        lines(72.0, 380.0, &["Over the pictures."]).concat(),
        grid(&xs, &[340.0, 280.0]),
        picture(80.0, 290.0, 60.0, 40.0),
        picture(280.0, 290.0, 60.0, 40.0),
        lines(72.0, 240.0, &["Over the labels."]).concat(),
        grid(&xs, &[200.0, 170.0, 140.0]),
        "/Artifact BMC\n".to_string(),
        set(10.0, 80.0, 180.0, "drawn beside"),
        set(10.0, 280.0, 180.0, "the text"),
        "EMC\n".to_string(),
        picture(80.0, 145.0, 20.0, 20.0),
        lines(72.0, 100.0, &["Under them."]).concat(),
    ];
    exports(
        &untagged(&[content.concat()]),
        r#"
        page 0
        p Over the pictures.
        img "-" 0/0/0
        img "-" 0/0/1
        p Over the labels.
        table 2x2
          td 0,0
          td 0,1
          td 1,0
            img "-" 0/0/2
          td 1,1
        p Under them.
        "#,
    );
}

/// A page whose text runs down it or at an angle has it in the order its
/// content draws it, its images among it, and is named.
#[test]
fn a_page_with_no_order_to_infer_has_its_text_as_it_is_drawn() {
    let turned = |x: f64, text: &str| format!("BT /F1 10 Tf 0 1 -1 0 {x} 60 Tm ({text}) Tj ET\n");
    let first = [
        turned(300.0, "Third as it stands"),
        turned(100.0, "First as it stands"),
        turned(112.0, "and the line under it"),
        picture(200.0, 60.0, 40.0, 40.0),
        set(10.0, 72.0, 30.0, "One line across."),
    ];
    let doc = untagged(&[first.concat(), set(10.0, 72.0, 340.0, "Upright.")]);
    let declined = ExportWarning::OrderDeclined {
        page: 0,
        reason: DeclineReason::RotatedText,
    };
    exports_with(
        &doc,
        &ExportOptions::default(),
        r#"
        page 0
        p Third as it stands
        p First as it stands and the line under it
        img "-" 0/0/0
        p One line across.
        page 1
        p Upright.
        "#,
        &[declined],
    );

    // Down the page, its lines from the right to the left.
    let down = |x: u32, text: &str| {
        let codes: String = text.bytes().map(|c| format!("{c:04X}")).collect();
        format!("BT /F2 12 Tf {x} 200 Td <{codes}> Tj ET\n")
    };
    let content = [
        down(240, "abcd"),
        down(220, "efg"),
        down(160, "hijk"),
        down(140, "l"),
        "BT /F0 10 Tf 20 20 Td (One line across.) Tj ET\n".to_string(),
    ];
    let declined = ExportWarning::OrderDeclined {
        page: 0,
        reason: DeclineReason::VerticalWriting,
    };
    exports_with(
        &tagged(&[&content.concat()], "[]", &[]),
        &hidden(),
        "
        page 0
        p \u{4e00}\u{4e01}\u{4e02}\u{4e03}\u{4e04}\u{4e05}\u{4e06}
        p \u{4e07}\u{4e08}\u{4e09}\u{4e0a}\u{4e0b}
        p One line across.
        ",
        &[declined],
    );
}

/// A paragraph is one block whatever stands in it: a word at another size, an
/// exponent, a line drawn at an angle across it, a picture beside it. It ends
/// where a gap is, and where a picture stands between two of its lines.
#[test]
fn a_paragraph_ends_at_a_gap_and_at_nothing_that_stands_in_it() {
    let content = [
        set(10.0, 72.0, 340.0, "The first line of it, at 5 m"),
        "BT /F1 6 Tf 178.71 343.3 Td (2) Tj /F1 10 Tf 3.34 -3.3 Td (, and it goes on) Tj ET\n"
            .to_string(),
        set(10.0, 72.0, 328.0, "to the second, where a mark"),
        "BT /F1 40 Tf 0.7 0.7 -0.7 0.7 60 200 Tm (DRAFT) Tj ET\n".to_string(),
        set(10.0, 72.0, 316.0, "is drawn across the page, and to"),
        picture(260.0, 300.0, 40.0, 24.0),
        set(10.0, 72.0, 304.0, "the last."),
        set(10.0, 72.0, 270.0, "Another, with a picture"),
        picture(72.0, 257.0, 100.0, 10.0),
        set(10.0, 72.0, 246.0, "between its lines."),
    ];
    exports(
        &untagged(&[content.concat()]),
        r#"
        page 0
        p The first line of it, at 5 m2, and it goes on to the second, where a mark is drawn across the page, and to the last.
        img "-" 0/0/0
        p DRAFT
        p Another, with a picture
        img "-" 0/0/1
        p between its lines.
        "#,
    );
}

/// A formula an inference finds is one part of the text where it stands, or a
/// block where it stands alone, whichever lines of the page draw it; one in a
/// running head is no part of the export, and nothing is said of it.
#[test]
fn an_inferred_formula_stands_where_it_is_drawn() {
    let source = "The sum <math><mi>a</mi><mo>−</mo><mfrac><mn>1</mn><mi>x</mi></mfrac></math> \
                  is small, and\n\n\
                  <math display=\"block\"><mi>y</mi><mo>≤</mo><mfrac><mn>1</mn><mi>x</mi></mfrac>\
                  </math>\n\nis smaller.\n";
    let doc = markdown(source, &OpenOptions::at_page(400.0, 300.0));
    let export = exports_with(
        &doc,
        &hidden(),
        r"
        page 0
        p The sum [\( a - \frac{1}{x} \)] is small, and
        formula \[ y \leq \frac{1}{x} \]
        p is smaller.
        ",
        &[],
    );
    assert_inferred(&export.blocks);

    let sign = |y: u32| {
        format!("BT /F0 9 Tf 20 {y} Td (Where x ) Tj /F1 9 Tf (|) Tj /F0 9 Tf ( 1) Tj ET\n")
    };
    let page = |text: &str| sign(228) + &format!("BT /F0 12 Tf 20 160 Td ({text}) Tj ET\n");
    // An index no other page has, on a line of its own under the head's.
    let partly = page("Four.") + "BT /F0 6 Tf 66 224.6 Td (n) Tj ET\n";
    let contents = [
        page("One."),
        page("Two."),
        page("Three."),
        sign(160),
        partly,
    ];
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    exports_with(
        &tagged(&contents, "[]", &[]),
        &hidden(),
        r"
        page 0
        p One.
        page 1
        p Two.
        page 2
        p Three.
        page 3
        p Where [\( \mathrm{x} \geq 1 \)]
        page 4
        p n
        p Four.
        ",
        &[ExportWarning::FormulaUnread { page: 4 }],
    );
}

/// A page the tree says nothing of is read as one of a document with no tree is,
/// beside the others of its kind before and after it: its running head is known
/// by theirs, and a table that goes on from one to the next is one.
#[test]
fn a_page_the_tree_says_nothing_of_is_read_as_one_with_no_tree() {
    let head = "BT /F0 9 Tf 20 226 Td (A running head) Tj ET\n";
    let row = |y: f64, a: &str, b: &str| {
        let text =
            |x: u32, text: &str| format!("BT /F0 10 Tf {x} {} Td ({text}) Tj ET\n", y - 14.0);
        text(24, a) + &text(124, b)
    };
    let text = |y: u32, text: &str| format!("BT /F0 12 Tf 20 {y} Td ({text}) Tj ET\n");
    let xs = [20.0, 120.0, 220.0];
    let second = [
        head.to_string(),
        text(190, "Untagged."),
        grid(&xs, &[60.0, 40.0, 20.0]),
        row(60.0, "a", "b"),
        row(40.0, "c", "d"),
    ];
    let third = [
        head.to_string(),
        grid(&xs, &[210.0, 190.0]),
        row(210.0, "e", "f"),
        text(100, "Untagged too."),
        "q 30 0 0 30 20 50 cm /Im0 Do Q\n".to_string(),
    ];
    let contents = [
        marked(0, 20, 200, "(Tagged.)"),
        second.concat(),
        third.concat(),
        head.to_string() + &text(190, "And this."),
        marked(0, 20, 200, "(Tagged as well.)"),
    ];
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    let tree = format!(
        "[{} {}]",
        element("P", 0, "0", ""),
        element("P", 4, "0", "")
    );
    let export = exports_with(
        &tagged(&contents, &tree, &[]),
        &ExportOptions::default(),
        r#"
        page 0
        p Tagged.
        page 1
        p Untagged.
        table 3x2
          td 0,0
            p a
          td 0,1
            p b
          td 1,0
            p c
          td 1,1
            p d
          td 2,0
            page 2
            p e
          td 2,1
            p f
        p Untagged too.
        img "-" 2/0/0
        page 3
        p And this.
        page 4
        p Tagged as well.
        "#,
        &[1, 2, 3].map(|page| ExportWarning::Untagged { page }),
    );
    let of = |text: &str| {
        let block = export.blocks.iter().find(|block| match block {
            ExportBlock::Paragraph { content, .. } => self::text(content) == text,
            _ => false,
        });
        match block {
            Some(ExportBlock::Paragraph { provenance, .. }) => provenance.inferred(),
            _ => panic!("no {text:?}"),
        }
    };
    let read = [
        "Tagged.",
        "Untagged.",
        "Untagged too.",
        "And this.",
        "Tagged as well.",
    ]
    .map(of);
    assert_eq!(read, [false, true, true, true, false]);
}
