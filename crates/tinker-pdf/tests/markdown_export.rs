//! A document's text with its structure: [`Document::export`]
//! (`docs/design/markdown-export.md`).
//!
//! What an export must hold is stated by the document it is read from: a
//! source this engine lays out and tags itself, Markdown or XHTML, whose
//! headings, lists, tables and images are there to be read in the source, and
//! pages written here whose tags are written with them. Each is compared as an
//! outline of the whole export ([`outline`]), so a block too many or in the
//! wrong place fails as one that is missing does, and each is written as
//! Markdown and read back ([`reads_back`]). What is cut into chunks is held to
//! the sentences of the export ([`cut_well`]). Every committed document and
//! book is held to both.

#![cfg(feature = "markdown")]
#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod cbz_support;
mod epub_support;
mod export_support;
mod written_support;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use epub_support::{ocf_zip, OcfEntry};
use export_support::{cut_well, reads_back, Json};
use tinker_pdf::export::{
    Chunk, ChunkOptions, ExportCell, ExportFormula, ExportImage, ExportItem, ExportWarning,
    ImagePlacement, Inline, LinkTarget, Provenance,
};
use tinker_pdf::{
    DeclineReason, Document, Export, ExportBlock, ExportOptions, InferenceOptions, OpenOptions,
    TableWarning,
};
use tinker_pdf_content::sentence_boundaries;
use tinker_pdf_cos::build::{DocumentBuilder, ImageData};
use tinker_pdf_xml::html::NodeData;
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

/// `content` as an outline has it: what is emphasised in asterisks and a link in
/// brackets as Markdown has them, and an image and a formula in brackets alone.
fn text(content: &[Inline]) -> String {
    let parts = content.iter().map(|part| match part {
        Inline::Text(text) => text.clone(),
        Inline::Image(image) => format!("[{}]", shown(image)),
        Inline::Formula(formula) => format!("[{}]", formula.zone.latex().unwrap_or_default()),
        Inline::Emphasis {
            strong,
            emphasis,
            content,
        } => {
            assert!(strong | emphasis, "{content:?} is marked with nothing");
            let mark = "*".repeat(usize::from(*emphasis) + 2 * usize::from(*strong));
            format!("{mark}{}{mark}", text(content))
        }
        Inline::Link { target, content } => format!("[{}]({})", text(content), goes(target)),
        other => format!("[{other:?}]"),
    });
    parts.collect()
}

/// Where a link goes, as an outline has it.
fn goes(target: &LinkTarget) -> String {
    let name = |named: &Option<String>| match named {
        Some(name) => format!(" {name:?}"),
        None => String::new(),
    };
    match target {
        LinkTarget::Uri(uri) => uri.clone(),
        LinkTarget::Page { page, named } => format!("page {page}{}", name(named)),
        LinkTarget::Remote { file, page, named } => {
            let page = page.map_or(String::new(), |page| format!(" page {page}"));
            format!("{file}{page}{}", name(named))
        }
        other => format!("{other:?}"),
    }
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
    reads_back(&export);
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
/// bytes each, `/F3` one whose letters read as the Hebrew ones from U+05D0 on,
/// `/Im0` an image, object 30, and `/Fm0` object 40, where that is a form. `/B0`,
/// `/I0` and `/Z0` are Helvetica's bold, its oblique and its bold oblique, `/C0` is
/// Courier, and `/B1`, `/I1` and `/I2` faces that are not named so and say it
/// otherwise: one flagged bold, one flagged italic and one whose angle is stated.
/// Object 60 is the first page's annotations and so on, 58 the catalog's `/Dests` and
/// 59 its tree of named destinations, where there are such.
fn tagged(pages: &[&str], tree: &str, objects: &[(u32, String)]) -> Document {
    let mut file: Vec<(u32, String)> = Vec::new();
    let kids = 10..10 + u32::try_from(pages.len()).expect("a few pages");
    let kids: String = kids.map(|page| format!("{page} 0 R ")).collect();
    let catalog = "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R /Dests 58 0 R \
                   /Names << /Dests 59 0 R >> >>";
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
    file.push((9, format!("{face} /ToUnicode 31 0 R >>")));
    let reads = "1 beginbfrange\n<61> <7A> <05D0>\nendbfrange\n";
    file.push((31, stream("", reads)));
    for (number, name) in [(32, "Bold"), (33, "Oblique"), (34, "BoldOblique")] {
        file.push((number, format!("{face}-{name} >>")));
    }
    let typed = "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>";
    file.push((38, typed.to_string()));
    for (number, says) in [
        (35, "/Flags 262176"),
        (36, "/Flags 96"),
        (37, "/Flags 32 /ItalicAngle -11"),
    ] {
        let font = format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Quill{number} \
             /Encoding /WinAnsiEncoding /FontDescriptor << /Type /FontDescriptor \
             /FontName /ABCDEF+Quill{number} /MissingWidth 500 {says} >> >>"
        );
        file.push((number, font));
    }
    for (at, content) in (0u32..).zip(pages) {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 240] /Contents {} 0 R /Annots {} 0 R \
             /Resources \
             << /Font << /F0 3 0 R /F1 4 0 R /F2 7 0 R /F3 9 0 R /B0 32 0 R /I0 33 0 R /Z0 34 0 R \
             /B1 35 0 R /I1 36 0 R /I2 37 0 R /C0 38 0 R >> \
             /XObject << /Im0 30 0 R /Fm0 40 0 R >> >> >>",
            20 + at,
            60 + at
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
/// content streams, `/F1` in them Helvetica, `/B1` its bold face, `/C1` Courier,
/// `/S1` Symbol and `/Im` an image.
fn untagged(pages: &[String]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_base_font(b"B1", b"Helvetica-Bold");
    builder.add_base_font(b"C1", b"Courier");
    builder.add_base_font(b"S1", b"Symbol");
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

/// A text set as a typewriter would, its characters six points wide and its lines
/// twelve apart, down a page or a column of it.
struct Typed {
    /// Where its lines start, where the next of them stands, and how many characters
    /// one has room for.
    x: f64,
    y: f64,
    room: usize,
    out: String,
}

impl Typed {
    fn at(x: f64, y: f64, room: usize) -> Typed {
        let out = String::new();
        Typed { x, y, room, out }
    }

    /// Sets `text`, a line ended where the next word has no room, its first line
    /// `first` characters in and those after it `rest`.
    fn text(mut self, first: usize, rest: usize, text: &str) -> Typed {
        let mut line = String::new();
        let mut inset = first;
        for word in text.split(' ') {
            let there = inset + line.chars().count() + 1 + word.chars().count();
            if !line.is_empty() && there > self.room {
                self = self.line(inset, &line);
                line.clear();
                inset = rest;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        self.line(inset, &line)
    }

    fn line(mut self, inset: usize, line: &str) -> Typed {
        let x = self.x + 6.0 * inset as f64;
        // The bullet and the dash as the face's encoding has them (Annex D.2).
        let line = line
            .replace('\u{2022}', "\\225")
            .replace('\u{2014}', "\\227")
            .replace('(', "\\(")
            .replace(')', "\\)");
        let _ = writeln!(self.out, "BT /C1 10 Tf {x} {} Td ({line}) Tj ET", self.y);
        self.y -= 12.0;
        self
    }

    /// Leaves `points` empty.
    fn gap(mut self, points: f64) -> Typed {
        self.y -= points;
        self
    }

    /// Sets a line in the face `face` at `size`, that much further down.
    fn heading(mut self, face: &str, size: f64, text: &str) -> Typed {
        let _ = writeln!(
            self.out,
            "BT /{face} {size} Tf {} {} Td ({text}) Tj ET",
            self.x, self.y
        );
        self.y -= 1.2 * size;
        self
    }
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
#[cfg(feature = "epub")]
#[test]
fn a_tagged_document_exports_the_blocks_its_source_states() {
    let doc = markdown(NOTES, &OpenOptions::at_page(400.0, 1000.0));
    exports(
        &doc,
        "
        page 0
        h1 Release notes
        p A paragraph of two lines, with *emphasis* in it.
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
        h1 The *first* chapter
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
            p A **bold** one
          td 2,1
            p 1
          td 2,2
            p 2
        p Before it.
        img "A coloured dot" 3/0/0
        p In a line [img "the same" 3/0/1] of text.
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

/// A cell that spans down into the pages exported stands in its own column of the
/// first row they hold, among those that start in it.
#[test]
fn a_cell_from_an_earlier_page_stands_in_its_own_column() {
    let contents = [
        marked(0, 20, 200, "(a)") + &marked(1, 80, 200, "(b)") + &marked(2, 140, 200, "(c)"),
        marked(0, 20, 200, "(d)") + &marked(1, 140, 200, "(e)") + &marked(2, 20, 180, "(f)"),
    ];
    let cell =
        |page: u32, mcid: u32, entries: &str| element("TD", page, &mcid.to_string(), entries);
    let rows = [
        cell(0, 0, "") + &cell(0, 1, "/A << /O /Table /RowSpan 3 >>") + &cell(0, 2, ""),
        cell(1, 0, "") + &cell(1, 1, "/A << /O /Table /RowSpan 2 >>"),
        cell(1, 2, ""),
    ];
    let rows: String = rows
        .iter()
        .map(|cells| element("TR", 1, cells, ""))
        .collect();
    let doc = tagged(
        &[&contents[0], &contents[1]],
        &element("Table", 0, &rows, ""),
        &[],
    );
    exports_with(
        &doc,
        &pages(1..2),
        "
        page 1
        table 2x3
          td 0,0
            p d
          td 0,1 over 2x1
          td 0,2 over 2x1
            p e
          td 1,0
            p f
        ",
        &[],
    );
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

/// The namespace of MathML, as an object of a document.
const NAMESPACE: (u32, &str) = (
    50,
    "<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>",
);

/// An element of [`NAMESPACE`] on the first page.
fn mathml(kind: &str, kids: &str, entries: &str) -> String {
    element(kind, 0, kids, &format!("/NS 50 0 R {entries}"))
}

/// All that the element of a formula holds is read in the formula, and nothing of
/// it beside that: a letter drawn as another, which its element states, an
/// operator that draws nothing, white space of a width of its own, and the text
/// the formula's own element states. A text stated round the formula is read in
/// its place, and one that stands in its element beside the mathematics is a text.
#[test]
fn a_formula_says_all_that_its_element_holds() {
    let (namespace, says) = NAMESPACE;
    let reads =
        "3 beginbfrange\n<61> <7A> <4E00>\n<7C> <7C> <2265>\n<7E> <7E> <2009>\nendbfrange\n";
    let objects = [(namespace, says.to_string()), (6, stream("", reads))];
    let shown = [
        "/F0 12 Tf (Let \\() Tj",
        "(a) Tj",
        "/F1 12 Tf 40 Tz (~) Tj 100 Tz",
        "(|) Tj",
        "/F0 12 Tf (1) Tj",
        "(\\) hold.) Tj",
        "0 -20 Td (The first) Tj",
    ];
    let shown = shown.iter().enumerate();
    let shown: String = shown
        .map(|(mcid, show)| format!("/Span << /MCID {mcid} >> BDC {show} EMC\n"))
        .collect();
    let content = format!("BT 20 200 Td {shown}ET\n");
    let tokens = [
        mathml("mi", "1", "/ActualText (x)"),
        mathml("mo", "", "/ActualText <FEFF2062>"),
        mathml("mtext", "2", ""),
        mathml("mo", "3", ""),
        mathml("mn", "4", ""),
    ];
    let math = mathml("math", &tokens.concat(), "");
    let stated = "/ActualText (x is at least 1)";
    let p = |kids: &str, entries: &str| element("P", 0, kids, entries);
    let line = |formula: &str, entries: &str| {
        let formula = element("Formula", 0, &math, formula);
        p(&format!("0 {formula} 5"), entries) + &p("6", "")
    };
    let read = |tree: &str| tagged(&[&content], &format!("[{tree}]"), &objects);

    for entries in ["", stated] {
        let export = exports(
            &read(&line(entries, "")),
            r"
            page 0
            p Let ([\( x \geq 1 \)]) hold.
            p The first
            ",
        );
        assert_eq!(boxes(&export.blocks[1]).len(), 3, "the formula between two");
    }
    let doc = read(&line(stated, "/ActualText (Let x be 1 or more.)"));
    exports(
        &doc,
        "
        page 0
        p Let x be 1 or more.
        p The first
        ",
    );
    // As it is drawn, the letter is an upright one and the brackets are the formula's,
    // and so is the white space.
    exports_with(
        &doc,
        &hidden(),
        r"
        page 0
        p Let [\( (\mathrm{a} \geq 1) \)] hold. The first
        ",
        &[],
    );

    for (kind, wanted) in [
        ("Lbl", r"p [\( x \geq 1 \)] The first"),
        ("Caption", "formula \\( x \\geq 1 \\)\np The first"),
        ("Note", "formula \\( x \\geq 1 \\)\np The first"),
    ] {
        for entries in ["", stated] {
            let beside = element(kind, 0, "6", "");
            let formula = element("Formula", 0, &format!("{math} {beside}"), entries);
            let doc = read(&(p("0", "") + &formula + &p("5", "")));
            exports(&doc, &format!("page 0\np Let (\n{wanted}\np ) hold."));
        }
    }
}

/// A formula that two blocks have parts of is its characters in each, as its
/// element states them, and is named, but for one that is left out whole.
#[test]
fn a_formula_in_two_blocks_is_its_characters_as_stated() {
    let (namespace, says) = NAMESPACE;
    let content = [
        marked(0, 20, 200, "(a)"),
        marked(1, 30, 200, "(=)"),
        marked(2, 40, 200, "(b)"),
    ];
    let note = element("Note", 0, "2", "");
    let tokens = [
        mathml("mi", "0", "/ActualText (x)"),
        mathml("mo", "1", ""),
        mathml("mtext", &note, ""),
    ];
    let formula = element("Formula", 0, &mathml("math", &tokens.concat(), ""), "");
    let read = |tree: &str| tagged(&[&content.concat()], tree, &[(namespace, says.to_string())]);
    exports_with(
        &read(&formula),
        &ExportOptions::default(),
        "
        page 0
        p x =
        p b
        ",
        &[ExportWarning::FormulaUnread { page: 0 }],
    );
    exports(
        &read(&element("Artifact", 0, &formula, "")),
        "
        page 0
        ",
    );
}

/// **An untagged page exports its body, its tables and its images without its
/// furniture** (FT-25.4): the text in the order it is read, a column after the
/// other, whichever order the page draws it in; the notes after the body; each
/// ruled table whole, and each image where it stands, in a line, in a cell or
/// alone; and no running head and no page number.
#[cfg(feature = "epub")]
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
        p In a line [img "-" 3/0/1] of text.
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
        "BT /F0 12 Tf 20 20 Td (One line across.) Tj ET\n".to_string(),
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

/// The headings and the lists among `blocks`, one a line, and what an item holds
/// under it, without the labels the page draws the items with.
fn structure(blocks: &[ExportBlock]) -> String {
    fn put(blocks: &[ExportBlock], depth: usize, all: bool, out: &mut String) {
        let pad = "  ".repeat(depth);
        for block in blocks {
            let _ = match block {
                ExportBlock::Heading { level, content, .. } => {
                    writeln!(out, "{pad}h{level} {}", text(content))
                }
                ExportBlock::Paragraph { content, .. } if all => {
                    writeln!(out, "{pad}p {}", text(content))
                }
                ExportBlock::List {
                    ordered,
                    start,
                    items,
                    ..
                } => {
                    let _ = writeln!(out, "{pad}{}", if *ordered { "ol" } else { "ul" });
                    let mut number = *start;
                    for item in items {
                        number = item.value.unwrap_or(number);
                        let _ = writeln!(out, "{pad}  li {number}");
                        put(&item.blocks, depth + 2, true, out);
                        number += 1;
                    }
                    Ok(())
                }
                _ => Ok(()),
            };
        }
    }
    let mut out = String::new();
    put(blocks, 0, false, &mut out);
    out
}

/// **What a tagged document states is inferred with its tags hidden** (FT-25.5): the
/// headings with their levels, from how they are set beside the text, and the lists
/// with their numbers and their nesting, from the marks they are drawn with and where
/// those stand, over a page's end too.
#[cfg(feature = "epub")]
#[test]
fn an_untagged_document_infers_the_headings_and_lists_its_tagged_twin_states() {
    let same = |doc: &Document| {
        let (tagged, hidden) = (doc.export(&ExportOptions::default()), doc.export(&hidden()));
        assert_inferred(&hidden.blocks);
        assert_eq!(structure(&hidden.blocks), structure(&tagged.blocks));
        structure(&hidden.blocks)
    };
    // All but the heading of the sixth level, which is set smaller than the text is,
    // and is a paragraph in bold to whoever is not told.
    let (all, deepest) = NOTES.split_once("\n######").expect("the last of the notes");
    let read = same(&markdown(all, &OpenOptions::at_page(400.0, 1000.0)));
    assert_eq!(read.matches("li ").count(), 8, "{read}");
    let doc = markdown(NOTES, &OpenOptions::at_page(400.0, 1000.0)).export(&hidden());
    let last = format!("p **{}**", deepest.trim());
    assert_eq!(outline(&doc.blocks).lines().last(), Some(last.as_str()));

    let doc = book("", CHAPTER, &OpenOptions::at_page(300.0, 240.0));
    let read = same(&doc);
    assert_eq!(read.matches("li ").count(), 5, "{read}");
    assert!(read.contains("h3 A table"), "{read}");
    // And the paragraph that the page's end cuts is one.
    let paragraphs = |export: &Export| {
        let lines = outline(&export.blocks);
        lines
            .lines()
            .find(|line| line.starts_with("p "))
            .map(str::to_string)
    };
    let tagged = doc.export(&ExportOptions::default());
    assert_eq!(paragraphs(&doc.export(&hidden())), paragraphs(&tagged));
}

/// What `pages` are, each of texts set down it.
fn typed(pages: Vec<Vec<Typed>>) -> Document {
    let pages = pages.into_iter().map(|texts| {
        let texts = texts.into_iter().map(|text| text.out);
        texts.collect::<String>()
    });
    untagged(&pages.collect::<Vec<_>>())
}

/// **A paragraph starts where the way the document is set says that one does**: at
/// a first line set in, at white space, at a line that starts further out than the
/// ones under it, or after a line that was ended with room left; not at a capital
/// that a line happens to open with, nor where the lines of a quotation, set in at
/// both sides, end.
#[cfg(feature = "epub")]
#[test]
fn a_paragraph_starts_where_the_document_says_one_does() {
    let page = |page: Typed, wanted: &str| exports(&typed(vec![vec![page]]), wanted);
    page(
        Typed::at(72.0, 380.0, 44)
            .text(0, 0, "Here the text begins, and it says nothing of what it is to say, for that comes later on.")
            .text(3, 0, "Then a paragraph with its first line set in, of which the last line is a full one, see now.")
            .text(3, 0, "So nothing but where it starts tells this. A line of it opens with a capital letter. That starts no other.")
            .text(3, 0, "\u{2014} You have not, one of them said.")
            .text(3, 0, "\u{2014} But I have, said the other of them.")
            .text(3, 0, "\u{2014} When, was what the first asked then?")
            .text(3, 0, "\u{2014} Now."),
        "
        page 0
        p Here the text begins, and it says nothing of what it is to say, for that comes later on.
        p Then a paragraph with its first line set in, of which the last line is a full one, see now.
        p So nothing but where it starts tells this. A line of it opens with a capital letter. That starts no other.
        p \u{2014} You have not, one of them said.
        p \u{2014} But I have, said the other of them.
        p \u{2014} When, was what the first asked then?
        p \u{2014} Now.
        ",
    );
    page(
        Typed::at(72.0, 380.0, 44)
            .text(0, 0, "White space is under this paragraph. Its last line is full, or all but a letter.")
            .gap(6.0)
            .text(0, 0, "So it is under this one, though no more than half a line of it, and a table of the space.")
            .gap(6.0)
            .text(0, 0, "The third."),
        "
        page 0
        p White space is under this paragraph. Its last line is full, or all but a letter.
        p So it is under this one, though no more than half a line of it, and a table of the space.
        p The third.
        ",
    );
    page(
        Typed::at(72.0, 380.0, 44)
            .text(0, 0, "Nothing is between these but that the line which ends one of them was ended so.")
            .text(0, 0, "Then the next opens with a capital, as the lines of a letter typed by hand do.")
            .text(0, 0, "This one has room in a line that a name is at the end of, for it was Ann, Ben and")
            .text(0, 0, "then Cas."),
        "
        page 0
        p Nothing is between these but that the line which ends one of them was ended so.
        p Then the next opens with a capital, as the lines of a letter typed by hand do.
        p This one has room in a line that a name is at the end of, for it was Ann, Ben and then Cas.
        ",
    );
    page(
        Typed::at(72.0, 380.0, 44)
            .text(0, 0, "What follows was said by somebody else, and is set in at both of its sides to say so:")
            .text(5, 5, "All of this is one and the")
            .text(5, 5, "same text, as Benedict and")
            .text(5, 5, "Barnabas say. None of its")
            .text(5, 5, "Lines has room for a word.")
            .text(0, 0, "And here the text goes on as it was before that, at its own width and with its own ends."),
        "
        page 0
        p What follows was said by somebody else, and is set in at both of its sides to say so:
        p All of this is one and the same text, as Benedict and Barnabas say. None of its Lines has room for a word.
        p And here the text goes on as it was before that, at its own width and with its own ends.
        ",
    );
    page(
        Typed::at(72.0, 380.0, 44)
            .text(0, 4, "Abel, A. The first book of a list of those, with the rest of what is said of it set in under that.")
            .text(0, 4, "Baker, B. The second of them, which is no longer than the first is, but is by another hand.")
            .text(0, 4, "Cole, C. The last."),
        "
        page 0
        p Abel, A. The first book of a list of those, with the rest of what is said of it set in under that.
        p Baker, B. The second of them, which is no longer than the first is, but is by another hand.
        p Cole, C. The last.
        ",
    );
}

/// **The cell of a table says how far its rows may go**, which its few rows do not:
/// two short ones are two paragraphs, and two that fill it are one.
#[test]
fn a_cell_says_how_long_its_rows_may_be() {
    let mut page = Typed::at(72.0, 380.0, 44)
        .text(0, 0, "A table is under this, whose cells hold little.")
        .gap(24.0);
    let top = page.y + 12.0;
    page.out += &grid(&[72.0, 202.0, 332.0], &[top, top - 36.0, top - 54.0]);
    let cell = |x: f64, row: f64| Typed::at(x + 4.0, top - 12.0 - row, 20);
    let cells = vec![
        cell(72.0, 0.0)
            .line(0, "Two rows that fill")
            .line(0, "It and so are one"),
        cell(202.0, 0.0).line(0, "One").line(0, "Two"),
        cell(72.0, 36.0).line(0, "Left"),
        cell(202.0, 36.0).line(0, "Right"),
    ];
    exports(
        &typed(vec![std::iter::once(page).chain(cells).collect()]),
        "
        page 0
        p A table is under this, whose cells hold little.
        table 2x2
          td 0,0
            p Two rows that fill It and so are one
          td 0,1
            p One
            p Two
          td 1,0
            p Left
          td 1,1
            p Right
        ",
    );
}

/// **What stands beside a paragraph ends none of its lines and sets none of them
/// in**: a picture at either side of them, or the large letter it opens with, which
/// is of its first word.
#[test]
fn a_paragraph_goes_on_beside_what_stands_in_its_column() {
    let mut page = Typed::at(72.0, 380.0, 44)
        .line(3, "A picture is at the end of some lines of")
        .line(0, "this one, below these two, that are full.");
    page.out += &picture(250.0, page.y - 26.0, 86.0, 34.0);
    page = page
        .line(0, "They are as full, though")
        .line(0, "No more than half as long")
        .line(0, "As the ones before those")
        .line(0, "Are, and these after them, where it goes on")
        .line(0, "under the picture to its end.")
        .line(3, "Then there is one with nothing beside it")
        .line(0, "but the page's edge.");
    page.out += &picture(72.0, page.y - 38.0, 78.0, 46.0);
    page = page
        .line(15, "This has one at the start of")
        .line(15, "its lines, of which one, and")
        .line(15, "No more, opens with what may")
        .line(15, "begin another paragraph, and")
        .line(0, "None of them does, for it goes on under it.")
        .line(3, "The end.");
    exports(
        &typed(vec![vec![page]]),
        r#"
        page 0
        p A picture is at the end of some lines of this one, below these two, that are full. They are as full, though No more than half as long As the ones before those Are, and these after them, where it goes on under the picture to its end.
        img "-" 0/0/0
        p Then there is one with nothing beside it but the page's edge.
        p This has one at the start of its lines, of which one, and No more, opens with what may begin another paragraph, and None of them does, for it goes on under it.
        img "-" 0/0/1
        p The end.
        "#,
    );

    let mut page = Typed::at(72.0, 380.0, 44);
    page.out += "BT /F1 34 Tf 72 356 Td (T) Tj ET\n";
    page = page
        .text(4, 4, "he first of these letters is a large one, as Those are that a chapter opens with. Three Lines are beside that, and one is not.")
        .text(3, 0, "The others are set in.")
        .text(3, 0, "Each of the paragraphs has one line of it so, and the rest of them not.")
        .text(3, 0, "The end.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        p The first of these letters is a large one, as Those are that a chapter opens with. Three Lines are beside that, and one is not.
        p The others are set in.
        p Each of the paragraphs has one line of it so, and the rest of them not.
        p The end.
        ",
    );
}

/// **A paragraph that a column's foot or a page's cuts is one**, and is on the page
/// it starts on: where the next column goes on with a small letter, or at the place
/// of its lines where a paragraph's first would be set in; over a picture too where
/// what it says goes on. One that ends there is one.
#[test]
fn a_paragraph_goes_on_over_a_column_s_foot_and_a_page_s() {
    let left = Typed::at(60.0, 380.0, 38)
        .line(0, "The text is in two columns, and each")
        .line(0, "of its paragraphs has its first line")
        .line(0, "set in by three.")
        .line(3, "This is one that the foot of this")
        .line(0, "column cuts, where its line is full.");
    let right = Typed::at(330.0, 380.0, 38)
        .line(0, "No first line is set so, and it goes")
        .line(0, "on in this one, though that before it")
        .line(0, "was the end of a sentence.")
        .line(3, "The last of the page is as full as")
        .line(0, "the rest, and ends a sentence there.");
    let mut next = Typed::at(60.0, 380.0, 38)
        .line(3, "This is set in, so it is another,")
        .line(0, "of two lines.")
        .line(3, "A picture is under this line, which");
    next.out += &picture(60.0, next.y - 30.0, 60.0, 36.0);
    let next = next
        .gap(42.0)
        .line(0, "goes on after that, and is full again")
        .line(0, "in this and all the rows of the page")
        .line(0, "but the second, and ends as A name of");
    let last = Typed::at(60.0, 380.0, 38)
        .line(0, "A Person does.")
        .line(0, "This is one, for all that the page is");
    let export = exports(
        &typed(vec![vec![left, right], vec![next], vec![last]]),
        r#"
        page 0
        p The text is in two columns, and each of its paragraphs has its first line set in by three.
        p This is one that the foot of this column cuts, where its line is full. No first line is set so, and it goes on in this one, though that before it was the end of a sentence.
        p The last of the page is as full as the rest, and ends a sentence there.
        page 1
        p This is set in, so it is another, of two lines.
        p A picture is under this line, which goes on after that, and is full again in this and all the rows of the page but the second, and ends as A name of A Person does.
        img "-" 1/0/0
        page 2
        p This is one, for all that the page is
        "#,
    );
    assert_eq!(export.warnings, []);

    // Where no first line is set in, what ends a sentence at the foot of a page is
    // the end of a paragraph, and what does not is none.
    let page = |lines: [&str; 4]| {
        let page = Typed::at(60.0, 380.0, 38);
        vec![lines.iter().fold(page, |page, line| page.line(0, line))]
    };
    exports(
        &typed(vec![
            page([
                "There is nothing between these pages,",
                "nor between their paragraphs, but the",
                "end of a line.",
                "A sentence is over where this is full.",
            ]),
            page([
                "So this is another paragraph, and its",
                "last line is on the page after it, as",
                "is no more than right for a line which",
                "is as full as this one is, and says of",
            ]),
            page([
                "No sentence that it is over. The rest",
                "of them, for there are three of these",
                "that are full, are here to say how far",
                "a line goes.",
            ]),
        ]),
        "
        page 0
        p There is nothing between these pages, nor between their paragraphs, but the end of a line.
        p A sentence is over where this is full.
        page 1
        p So this is another paragraph, and its last line is on the page after it, as is no more than right for a line which is as full as this one is, and says of No sentence that it is over. The rest of them, for there are three of these that are full, are here to say how far a line goes.
        page 2
        ",
    );
}

/// `words`, each of the letters `a` to `z` for the Hebrew ones, or of digits and
/// marks, set in 12 points from `x` to the left, as a line read from the right is
/// drawn: the first of each word is the furthest right.
fn from_the_right(mut x: f64, y: f64, words: &[&str]) -> String {
    let mut out = String::new();
    for word in words {
        let hebrew = word.bytes().all(|b| b.is_ascii_lowercase());
        for c in word.chars() {
            // Helvetica's own widths: `/F3` has no others.
            x -= if matches!(c, '.' | 'i' | 'l' | 'j' | 'f' | 't') {
                3.4
            } else {
                6.7
            };
            let face = if hebrew { "F3" } else { "F0" };
            let _ = writeln!(out, "BT /{face} 12 Tf {x:.1} {y} Td ({c}) Tj ET");
        }
        x -= 4.0;
    }
    out
}

/// **A list is read from the marks its items are drawn with**: each item has what
/// hangs under its text, a list set in under it, a paragraph of its own and a
/// picture before the next, and goes on over a column's foot and a page's.
#[test]
fn a_list_is_read_from_the_marks_it_is_drawn_with() {
    // Its lines hang under the text, and one list is in another.
    let page = Typed::at(72.0, 380.0, 44)
        .text(0, 0, "The text comes first, and is as wide as it may be, for the lines under it to say how wide:")
        .text(0, 2, "\u{2022} an item, which has more than one line of it, and the second hangs under its text")
        .text(0, 2, "\u{2022} Another.")
        .text(2, 5, "1. One in that. It goes on, in a second line, as Those above it do.")
        .text(2, 5, "2. Two.")
        .text(0, 2, "\u{2022} A third, after the ones in the second.")
        .text(0, 0, "Then the text goes on, and is no item of it at all, for it starts where the marks do.")
        .text(0, 3, "a) First")
        .text(0, 3, "b) Second")
        .text(3, 3, "And more of the second.")
        .text(0, 3, "c) Third")
        .text(0, 0, "The end of it is this one.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        p The text comes first, and is as wide as it may be, for the lines under it to say how wide:
        ul
          li \u{2022}
            p an item, which has more than one line of it, and the second hangs under its text
          li \u{2022}
            p Another.
            ol 1
              li 1.
                p One in that. It goes on, in a second line, as Those above it do.
              li 2.
                p Two.
          li \u{2022}
            p A third, after the ones in the second.
        p Then the text goes on, and is no item of it at all, for it starts where the marks do.
        ol 1
          li a)
            p First
          li b)
            p Second
            p And more of the second.
          li c)
            p Third
        p The end of it is this one.
        ",
    );
    // They start where the marks do.
    let page = Typed::at(72.0, 380.0, 44)
        .text(
            0,
            0,
            "What the parties agree to is this, and it is no more than what it says it is:",
        )
        .text(
            0,
            0,
            "4. The first of them pays the second a sum that is known to both, on the day that is.",
        )
        .text(0, 0, "5. The second pays none.")
        .text(
            0,
            0,
            "6. Neither of them says a word about it to a third, who would tell.",
        )
        .text(0, 0, "Signed by both.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        p What the parties agree to is this, and it is no more than what it says it is:
        ol 4
          li 4.
            p The first of them pays the second a sum that is known to both, on the day that is.
          li 5.
            p The second pays none.
          li 6.
            p Neither of them says a word about it to a third, who would tell.
        p Signed by both.
        ",
    );
    // The marks hang in the margin, and the text of an item is set as the rest is.
    let page = Typed::at(72.0, 380.0, 44)
        .text(3, 3, "The marks of these hang in the margin, and the text of an item is set as all the rest is.")
        .text(0, 3, "1. The first of them, which has more than a line, so that it hangs.")
        .text(0, 3, "2. The second.")
        .text(3, 3, "This is none of the second's.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        p The marks of these hang in the margin, and the text of an item is set as all the rest is.
        ol 1
          li 1.
            p The first of them, which has more than a line, so that it hangs.
          li 2.
            p The second.
        p This is none of the second's.
        ",
    );

    let left = Typed::at(60.0, 380.0, 38)
        .heading("F1", 14.0, "Over columns")
        .text(0, 0, "Columns are as wide as this one, so that the lines of a list in it are no wider than these are.")
        .text(0, 3, "1. An item in the first column, with more than a line of it.")
        .text(0, 3, "2. The second is cut by the column's foot, for it has as much to say as");
    let right = Typed::at(330.0, 380.0, 38)
        .text(
            3,
            3,
            "that and then the rest of it, which is up here at the head of the next.",
        )
        .text(
            0,
            3,
            "3. The third is all here, and has more than one line too, as they have.",
        )
        .text(0, 0, "Then two that are on two pages:")
        .text(0, 2, "\u{2022} A bullet")
        .text(0, 2, "\u{2022} Another, over");
    let next = Typed::at(60.0, 380.0, 38).text(0, 2, "\u{2022} The third is on the last page.");
    exports(
        &typed(vec![vec![left, right], vec![next]]),
        "
        page 0
        h1 Over columns
        p Columns are as wide as this one, so that the lines of a list in it are no wider than these are.
        ol 1
          li 1.
            p An item in the first column, with more than a line of it.
          li 2.
            p The second is cut by the column's foot, for it has as much to say as that and then the rest of it, which is up here at the head of the next.
          li 3.
            p The third is all here, and has more than one line too, as they have.
        p Then two that are on two pages:
        ul
          li \u{2022}
            p A bullet
          li \u{2022}
            p Another, over
          li \u{2022}
            page 1
            p The third is on the last page.
        ",
    );

    // A mark by its face, or by what is beside it: two dashes, and a picture between.
    let mut page = Typed::at(72.0, 380.0, 44).text(
        0,
        0,
        "The marks are of another face here, but the text is as it was, and is as wide as before.",
    );
    for text in ["one of a face of symbols", "another, of the same"] {
        page.out += &format!("BT /S1 10 Tf 80 {} Td (\\267) Tj ET\n", page.y);
        page = page.text(5, 5, text);
    }
    page = page
        .text(0, 0, "Dashes are marks too where there are two of them:")
        .text(2, 4, "\u{2014} one of them")
        .text(2, 4, "\u{2014} the other");
    page.out += &picture(108.0, page.y - 30.0, 60.0, 36.0);
    page = page
        .gap(38.0)
        .text(2, 4, "\u{2014} and one after a picture")
        .text(0, 0, "The end.");
    exports(
        &typed(vec![vec![page]]),
        r#"
        page 0
        p The marks are of another face here, but the text is as it was, and is as wide as before.
        ul
          li •
            p one of a face of symbols
          li •
            p another, of the same
        p Dashes are marks too where there are two of them:
        ul
          li —
            p one of them
          li —
            p the other
            img "-" 0/0/0
          li —
            p and one after a picture
        p The end.
        "#,
    );

    // Read from the right, where all of it is the other way about.
    let page = [
        from_the_right(260.0, 200.0, &["abcde", "aebdc", "dea", "bcdea", "ebd"]),
        from_the_right(260.0, 186.0, &["bdeac", "eb", "aebdc", "dea"]),
        from_the_right(
            260.0,
            172.0,
            &["1.", "abc", "deabc", "eabd", "ceabd", "aed"],
        ),
        from_the_right(242.0, 158.0, &["debca", "eab"]),
        from_the_right(260.0, 144.0, &["2.", "deb"]),
        from_the_right(244.0, 130.0, &["1.", "aeb"]),
        from_the_right(244.0, 116.0, &["2.", "ced"]),
        from_the_right(260.0, 102.0, &["abcde", "aebdc"]),
    ];
    exports_with(
        &tagged(&[&page.concat()], "[]", &[]),
        &hidden(),
        "
        page 0
        p \u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4} \u{5d0}\u{5d4}\u{5d1}\u{5d3}\u{5d2} \u{5d3}\u{5d4}\u{5d0} \u{5d1}\u{5d2}\u{5d3}\u{5d4}\u{5d0} \u{5d4}\u{5d1}\u{5d3} \u{5d1}\u{5d3}\u{5d4}\u{5d0}\u{5d2} \u{5d4}\u{5d1} \u{5d0}\u{5d4}\u{5d1}\u{5d3}\u{5d2} \u{5d3}\u{5d4}\u{5d0}
        ol 1
          li 1.
            p \u{5d0}\u{5d1}\u{5d2} \u{5d3}\u{5d4}\u{5d0}\u{5d1}\u{5d2} \u{5d4}\u{5d0}\u{5d1}\u{5d3} \u{5d2}\u{5d4}\u{5d0}\u{5d1}\u{5d3} \u{5d0}\u{5d4}\u{5d3} \u{5d3}\u{5d4}\u{5d1}\u{5d2}\u{5d0} \u{5d4}\u{5d0}\u{5d1}
          li 2.
            p \u{5d3}\u{5d4}\u{5d1}
            ol 1
              li 1.
                p \u{5d0}\u{5d4}\u{5d1}
              li 2.
                p \u{5d2}\u{5d4}\u{5d3}
        p \u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4} \u{5d0}\u{5d4}\u{5d1}\u{5d3}\u{5d2}
        ",
        &[],
    );
}

/// **A paragraph that opens as an item does is a paragraph where nothing says that
/// it is one**: a year, a number with a point in it, an initial, the number of a
/// heading or of a clause with none after it, or what somebody says after a dash.
#[test]
fn a_paragraph_opening_with_a_number_is_not_a_list() {
    let page = Typed::at(72.0, 380.0, 44)
        .text(0, 0, "1. Introduction")
        .text(0, 0, "1984. The year is a number, and it has a stop after it, but no list is numbered so and stops at one.")
        .text(0, 0, "3.5 million of them were made, which is a number with a point in it and none at its end.")
        .text(0, 0, "A. Smith wrote that. It was a letter, and he had no more of them than the one he had of that.")
        .text(0, 0, "2) This is after no first one.")
        .text(0, 0, "\u{2014} Said by one, and by no other at all.")
        .text(0, 0, "(c) The owner of the letter, all rights in it reserved.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        p 1. Introduction
        p 1984. The year is a number, and it has a stop after it, but no list is numbered so and stops at one.
        p 3.5 million of them were made, which is a number with a point in it and none at its end.
        p A. Smith wrote that. It was a letter, and he had no more of them than the one he had of that.
        p 2) This is after no first one.
        p \u{2014} Said by one, and by no other at all.
        p (c) The owner of the letter, all rights in it reserved.
        ",
    );
}

/// **A heading is told by the size of its letters or by their weight**, and its level
/// by its size among the sizes the document's have; what ends as a sentence does is
/// none, nor is a line of what the headings are listed in, nor an item of a list.
#[test]
fn a_heading_is_told_by_its_size_or_its_weight() {
    let page = Typed::at(72.0, 390.0, 44)
        .heading("F1", 20.0, "A long title for one so short, that is")
        .heading("F1", 20.0, "in two lines")
        .text(0, 0, "The text is set in a face of its own, and It says how large the text of the document is.")
        .heading("F1", 14.0, "What is under it?")
        .text(0, 0, "Something that is no heading, for it is of the size of the text, and is as light as that.")
        .heading("F1", 13.6, "3. A size that is as good as the other")
        .text(0, 0, "And text.")
        .heading("B1", 10.0, "1. Bold")
        .text(0, 0, "It has a number, and so has the one below, but there is text between the two of them.")
        .heading("B1", 10.0, "2. Bold too")
        .text(0, 0, "So neither is an item of a list, as these are:")
        .heading("B1", 10.0, "1. A bold item")
        .heading("B1", 10.0, "2. The next")
        .heading("B1", 10.0, "Is a bold question of this size one?")
        .heading("B1", 10.0, "Or what introduces something:")
        .heading("F1", 8.0, "Small print is none.")
        .text(0, 0, "And here is the end of it, at last, in a paragraph of two lines, as most of them have.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        h1 A long title for one so short, that is in two lines
        p The text is set in a face of its own, and It says how large the text of the document is.
        h2 What is under it?
        p Something that is no heading, for it is of the size of the text, and is as light as that.
        h2 3. A size that is as good as the other
        p And text.
        h3 1. Bold
        p It has a number, and so has the one below, but there is text between the two of them.
        h3 2. Bold too
        p So neither is an item of a list, as these are:
        ol 1
          li 1.
            p **A bold item**
          li 2.
            p **The next**
        p **Is a bold question of this size one?**
        p **Or what introduces something:**
        p Small print is none.
        p And here is the end of it, at last, in a paragraph of two lines, as most of them have.
        ",
    );
    let page = Typed::at(72.0, 390.0, 44)
        .heading("F1", 20.0, "Contents")
        .heading("B1", 10.0, "The first . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . 1")
        .heading("B1", 10.0, "And another . . . . . . . . . . . . . . . . . . . . . . . . . . . . . 2")
        .text(0, 0, "Of the third .......................... 3")
        .text(0, 0, "Of the Fourth and of Every one after that Of Which there are some ............... 4")
        .text(0, 0, "And here is the end of it, at last, in a paragraph of two lines, as most of them have.");
    exports(
        &typed(vec![vec![page]]),
        "
        page 0
        h1 Contents
        p **The first . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . 1**
        p **And another . . . . . . . . . . . . . . . . . . . . . . . . . . . . . 2**
        p Of the third .......................... 3
        p Of the Fourth and of Every one after that Of Which there are some ............... 4
        p And here is the end of it, at last, in a paragraph of two lines, as most of them have.
        ",
    );
}

/// A line of text at 40, `y`, as the marked content `mcid`: each of `runs` the
/// operators that set it and what it says.
fn run_on(mcid: u32, y: u32, runs: &[(&str, &str)]) -> String {
    let runs = runs.iter().map(|(set, text)| format!("{set} ({text}) Tj "));
    let runs: String = runs.collect();
    format!("/Span << /MCID {mcid} >> BDC BT /F0 10 Tf 40 {y} Td {runs}ET EMC\n")
}

/// **What is drawn bold or in italics is marked so, and nothing else** (FT-25.6),
/// where the structure tree marks no text itself and where there is none: by the
/// name of the face it is in, or by what that says of itself, by a stroke that
/// emboldens it or a matrix that slants it.
#[test]
fn emphasis_marks_exactly_the_characters_drawn_emphasised() {
    const SET: &str = "/F0 10 Tf";
    const BOLD: &str = "/B0 10 Tf";
    const ITALIC: &str = "/I0 10 Tf";
    const BOTH: &str = "/Z0 10 Tf";
    let lines = [
        // Faces that are named so.
        vec![
            (SET, "A "),
            (BOLD, "bold face"),
            (SET, ", an "),
            (ITALIC, "italic"),
            (SET, " and "),
            (BOTH, "the two"),
            (SET, "."),
        ],
        // Faces that say so and are not.
        vec![
            (SET, "One "),
            ("/B1 10 Tf", "flagged bold"),
            (SET, ", one "),
            ("/I1 10 Tf", "italic"),
            (SET, ", one "),
            ("/I2 10 Tf", "at an angle"),
            (SET, "."),
        ],
        // A stroke as wide as a bold stem's would make it, and a hair one.
        vec![
            (SET, "It is "),
            ("2 Tr 0.3 w", "struck"),
            ("0 Tr", " heavier, or "),
            ("2 Tr 0.1 w", "outlined"),
            ("0 Tr", "."),
        ],
        // The upright face itself, slanted by as much as an italic is, and by less.
        vec![
            ("1 0 0.21 1 40 110 Tm", "Slanted"),
            ("1 0 0 1 80 110 Tm", "as a face is, and"),
            ("1 0 0.08 1 164 110 Tm", "askew"),
            ("1 0 0 1 200 110 Tm", "by a hair."),
        ],
        // A part of a word, and white space in the face of what is beside it.
        vec![
            (SET, "It is un"),
            (ITALIC, "believ"),
            (SET, "able "),
            (BOLD, " and so "),
            (SET, "on"),
            (BOLD, " "),
            (SET, " it goes."),
        ],
        // One in another, and one that ends in the middle of another.
        vec![
            (BOLD, "All of "),
            (BOTH, "this"),
            (BOLD, " is"),
            (SET, " here, and "),
            (BOLD, "one "),
            (BOTH, "two"),
            (ITALIC, " three"),
            (SET, "."),
        ],
        // Over a line's end.
        vec![(SET, "It goes "), (ITALIC, "over the")],
        vec![(ITALIC, "end of a"), (SET, " line.")],
        vec![(SET, "Nothing here is marked at all.")],
    ];
    let tops = [210, 185, 160, 110, 135, 85, 60, 48, 20];
    let page = |at: usize| run_on(at as u32, tops[at], &lines[at]);
    let content: String = (0..lines.len()).map(page).collect();
    let paragraphs = ["0", "1", "2", "4", "3", "5", "6 7", "8"];
    let paragraphs = paragraphs.map(|kids| element("P", 0, kids, ""));
    let doc = tagged(&[&content], &format!("[{}]", paragraphs.join(" ")), &[]);
    let wanted = "
        page 0
        p A **bold face**, an *italic* and ***the two***.
        p One **flagged bold**, one *italic*, one *at an angle*.
        p It is **struck** heavier, or outlined.
        p It is un*believ*able **and so** on it goes.
        p *Slanted* as a face is, and askew by a hair.
        p **All of *this* is** here, and **one *two*** *three*.
        p It goes *over the end of a* line.
        p Nothing here is marked at all.
        ";
    exports(&doc, wanted);
    exports_with(&doc, &hidden(), wanted, &[]);
}

/// Where the structure tree marks any text, with ISO 32000-2's `Em` and `Strong`,
/// its marks are the document's, whatever a text is drawn in, and they are all of
/// them.
#[test]
fn a_tree_that_marks_its_text_says_what_is_emphasised() {
    let bold = |mcid: u32, y: u32, text: &str| run_on(mcid, y, &[("/B0 10 Tf", text)]);
    let upright = |mcid: u32, y: u32, text: &str| run_on(mcid, y, &[("/F0 10 Tf", text)]);
    let content = [
        upright(0, 200, "Its title"),
        bold(1, 180, "It is"),
        upright(2, 168, "what it says"),
        bold(3, 156, "and no more"),
        upright(4, 144, "than that,"),
        upright(5, 132, "a note"),
        upright(6, 120, "of its own"),
    ];
    let mark = |kind: &str, kids: &str| element(kind, 0, kids, "");
    let note = mark("Note", &format!("5 {}", mark("Strong", "6")));
    let strong = mark("Strong", &format!("3 {}", mark("Em", &format!("4 {note}"))));
    let tree = [
        mark("H1", &mark("Strong", "0")),
        mark("P", &format!("1 {} {strong}", mark("Em", "2"))),
    ];
    let doc = tagged(&[&content.concat()], &format!("[{}]", tree.join(" ")), &[]);
    exports(
        &doc,
        "
        page 0
        h1 **Its title**
        p It is *what it says* **and no more *than that,***
        p a note **of its own**
        ",
    );
}

/// A heading and the head of a table's column are drawn in bold for what they are,
/// which is all that says; what is in bold in one that is not, or in italics, is
/// marked as it is in any other text.
#[cfg(feature = "epub")]
#[test]
fn a_heading_is_not_strong_for_being_drawn_in_bold() {
    let source = "# All *of* it\n\nA text, that is not, with **some** of it so.\n";
    let doc = markdown(source, &OpenOptions::at_page(400.0, 300.0));
    let wanted = "
        page 0
        h1 All *of* it
        p A text, that is not, with **some** of it so.
        ";
    exports(&doc, wanted);
    exports_with(&doc, &hidden(), wanted, &[]);

    let doc = book(
        "h1 { font-weight: normal } table, th, td { border: 1pt solid }",
        "<h1>A <b>part</b> of it</h1><table>\
         <tr><th>Its <i>head</i></th><th style='font-weight: normal'>and <b>another</b></th></tr>\
         <tr><td><b>one</b></td><td>two</td></tr></table>",
        &OpenOptions::at_page(400.0, 300.0),
    );
    exports(
        &doc,
        "
        page 0
        h1 A **part** of it
        table 2x2
          th 0,0
            p Its *head*
          th 0,1
            p and **another**
          td 1,0
            p **one**
          td 1,1
            p two
        ",
    );
}

/// What stands between two parts of a text that are marked alike, a space or an
/// image, is marked as they are; and the letter a paragraph opens with, dropped into
/// its rows, as the word is that it is the first of.
#[test]
fn a_mark_goes_on_over_what_stands_in_it() {
    let picture = |mcid: u32, x: u32| {
        format!("/Figure << /MCID {mcid} >> BDC q 8 0 0 8 {x} 200 cm /Im0 Do Q EMC\n")
    };
    let at = |mcid: u32, x: u32, face: &str, text: &str| {
        format!("/Span << /MCID {mcid} >> BDC BT /{face} 10 Tf {x} 200 Td ({text}) Tj ET EMC\n")
    };
    let content = [
        at(0, 40, "I0", "This"),
        picture(1, 62),
        at(2, 74, "I0", "and that"),
        picture(3, 116),
        at(4, 128, "F0", "and"),
        picture(5, 150),
        at(6, 162, "B0", "so on"),
    ];
    let figure = |mcid: &str| element("Figure", 0, mcid, "/Alt (dot)");
    let kids = format!("0 {} 2 {} 4 {} 6", figure("1"), figure("3"), figure("5"));
    let doc = tagged(&[&content.concat()], &element("P", 0, &kids, ""), &[]);
    exports(
        &doc,
        r#"
        page 0
        p *This [img "dot" 0/0/0] and that* [img "dot" 0/0/1] and [img "dot" 0/0/2] **so on**
        "#,
    );

    let rows = [
        (92.0, 352.0, "he paragraph opens with a letter that is set"),
        (92.0, 340.0, "to drop into its rows, and in bold, as such a"),
        (
            72.0,
            328.0,
            "letter often is, and that marks no word of it at",
        ),
        (72.0, 316.0, "all."),
    ];
    let rows = rows.map(|(x, y, text)| set(10.0, x, y, text)).concat();
    let page = format!("BT /B1 30 Tf 72 338 Td (T) Tj ET\n{rows}");
    let wanted = "
        page 0
        p The paragraph opens with a letter that is set to drop into its rows, and in bold, as such a letter often is, and that marks no word of it at all.
        ";
    exports_with(&untagged(&[page]), &hidden(), wanted, &[]);
}

/// The annotation of a link over `rect` that does what `does` says.
fn link(rect: [u32; 4], does: &str) -> String {
    let [left, foot, right, top] = rect;
    format!("<< /Type /Annot /Subtype /Link /Rect [{left} {foot} {right} {top}] {does} >>")
}

/// `/A` of a link to a URI.
fn to(uri: &str) -> String {
    format!("/A << /S /URI /URI ({uri}) >>")
}

/// A line of text: where it is down the page, and its runs, each with the link that is
/// round it.
type Linked<'t> = (u32, Vec<(&'t str, Option<usize>)>);

/// A document of two pages, the first of which has `paragraphs`, each of whose
/// characters is six points wide, and links that do what `links` say. A link is live
/// from two points before each of its runs to two past it, and where it is round no
/// run, at the foot of the page. In the structure tree a `Link` element holds the runs of
/// each with its annotation, over a line's end too.
fn linked(paragraphs: &[Vec<Linked>], links: &[String], others: &[(u32, String)]) -> Document {
    let (mut content, mut tree) = (String::new(), String::new());
    let mut areas: Vec<Vec<[u32; 4]>> = vec![Vec::new(); links.len()];
    let mut mcid = 0u32;
    for lines in paragraphs {
        let mut kids = String::new();
        let mut open: Option<(usize, String)> = None;
        let end = |open: &mut Option<(usize, String)>| {
            let link = open.take().map(|(link, kids)| {
                let own = format!("{kids} << /Type /OBJR /Obj {} 0 R >>", 70 + link);
                element("Link", 0, &own, "")
            });
            link.unwrap_or_default()
        };
        for (y, runs) in lines {
            let mut x = 40;
            for (text, link) in runs {
                let _ = writeln!(
                    content,
                    "/Span << /MCID {mcid} >> BDC BT /C0 10 Tf {x} {y} Td ({text}) Tj ET EMC"
                );
                let right = x + 6 * u32::try_from(text.len()).expect("a short line");
                if let Some(link) = link {
                    areas[*link].push([x - 2, y - 2, right + 2, y + 8]);
                }
                if open.as_ref().map(|(open, _)| *open) != *link {
                    kids += &end(&mut open);
                }
                match link {
                    Some(link) => {
                        let (_, kids) = open.get_or_insert_with(|| (*link, String::new()));
                        let _ = write!(kids, " {mcid}");
                    }
                    None => {
                        let _ = write!(kids, " {mcid}");
                    }
                }
                (x, mcid) = (right, mcid + 1);
            }
        }
        kids += &end(&mut open);
        tree += &element("P", 0, &kids, "");
    }
    let mut objects = others.to_vec();
    let numbers: String = (0..links.len())
        .map(|link| format!("{} 0 R ", 70 + link))
        .collect();
    objects.push((60, format!("[{numbers}]")));
    for ((number, does), areas) in (70u32..).zip(links).zip(areas) {
        let whole = areas.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let quads = areas.iter().map(|[left, foot, right, top]| {
            format!("{left} {top} {right} {top} {left} {foot} {right} {foot} ")
        });
        let quads = match areas.len() {
            0 | 1 => String::new(),
            _ => format!("/QuadPoints [{}]", quads.collect::<String>()),
        };
        let whole = whole.unwrap_or([40, 10, 200, 20]);
        objects.push((number, link(whole, &format!("{does} {quads}"))));
    }
    tagged(&[&content, ""], &format!("[{tree}]"), &objects)
}

/// **A link marks exactly the characters it is over, with where it goes** (FT-25.7): a
/// URI, a page of the document, a named destination in either of its tables and a place
/// in another file, a link over a line's end by its `/QuadPoints` and one round a part
/// of a word; by the tree's `Link` elements and, with that hidden, by where the links
/// are. One that is round nothing or goes nowhere is named, and one that no one can
/// follow is none.
#[test]
fn links_mark_exactly_their_characters() {
    let paragraphs = [
        vec![(
            200,
            vec![
                ("By ", None),
                ("its URI", Some(0)),
                (", a ", None),
                ("page", Some(1)),
                (", a ", None),
                ("name", Some(2)),
                (" or ", None),
                ("an old", Some(3)),
                (" one.", None),
            ],
        )],
        vec![
            (170, vec![("One over ", None), ("the end", Some(4))]),
            (
                158,
                vec![
                    ("of a line", Some(4)),
                    (", and half a w", None),
                    ("or", Some(5)),
                    ("d.", None),
                ],
            ),
        ],
        vec![(
            128,
            vec![
                ("Of ", None),
                ("two", Some(6)),
                (" ", None),
                ("files", Some(7)),
                (", or of ", None),
                ("none", Some(8)),
                (" and ", None),
                ("not seen", Some(9)),
                (".", None),
            ],
        )],
        vec![(98, vec![("Of ", None), ("a third", Some(12)), (".", None)])],
    ];
    let links = [
        to("https://example.com/a?b=c&d"),
        "/Dest [11 0 R /XYZ 0 100 null]".into(),
        "/A << /S /GoTo /D (chapter) >>".into(),
        "/Dest /old".into(),
        to("https://example.com/over"),
        to("https://example.com/\\303\\251\\377"),
        "/A << /S /GoToR /F (other.pdf) /D [4 /Fit] >>".into(),
        "/A << /S /GoToR /F << /Type /Filespec /F (b.pdf) >> /D (there) >>".into(),
        "/A << /S /JavaScript /JS (app.beep) >>".into(),
        format!("/F 2 {}", to("https://example.com/hidden")),
        to("https://example.com/none"),
        "/Dest (missing)".into(),
        "/A << /S /GoToR /F << /Type /Filespec /F (?.pdf) /UF <FEFF0431002E007000640066> >> \
         /D (there) >>"
            .into(),
    ];
    let others = [
        (
            58,
            "<< /old << /D [10 0 R /Fit] >> /chapter [10 0 R /Fit] >>".to_string(),
        ),
        (59, "<< /Names [(chapter) [11 0 R /Fit]] >>".to_string()),
    ];
    let doc = linked(&paragraphs, &links, &others);
    let wanted = r#"
        page 0
        p By [its URI](https://example.com/a?b=c&d), a [page](page 1), a [name](page 1 "chapter") or [an old](page 0 "old") one.
        p One over [the end of a line](https://example.com/over), and half a w[or](https://example.com/é%FF)d.
        p Of [two](other.pdf page 4) [files](b.pdf "there"), or of none and not seen.
        p Of [a third](б.pdf "there").
        page 1
        "#;
    let warnings = [
        ExportWarning::LinkGoesNowhere { page: 0, index: 8 },
        ExportWarning::LinkHoldsNoText { page: 0, index: 10 },
        ExportWarning::LinkGoesNowhere { page: 0, index: 11 },
    ];
    exports_with(&doc, &ExportOptions::default(), wanted, &warnings);
    exports_with(&doc, &hidden(), wanted, &warnings);
    let listed = doc.page(0).expect("the first page").links();
    assert_eq!(listed.len(), links.len(), "each at its place among them");
}

/// What a `Link` element claims is the link's wherever the annotation is, and one that
/// claims nothing leaves its link to what it is over, as a page with no tree does. Of
/// two over one text the last is the one, a link whose `/QuadPoints` leave its `/Rect`
/// is live over that, and one that takes in a picture is the picture's where it is over
/// most of it.
#[test]
fn a_link_is_an_element_s_or_else_what_it_is_over() {
    let at = |mcid: u32, x: u32, y: u32, text: &str| {
        format!("/Span << /MCID {mcid} >> BDC BT /C0 10 Tf {x} {y} Td ({text}) Tj ET EMC\n")
    };
    let objr = |number: u32| format!("<< /Type /OBJR /Obj {number} 0 R >>");
    let content = [
        at(0, 40, 200, "Here "),
        at(1, 70, 200, "or there"),
        at(2, 40, 170, "Two "),
        at(3, 64, 170, "of them"),
        at(4, 40, 140, "Out of bounds"),
        "/Figure << /MCID 5 >> BDC q 60 0 0 40 40 80 cm /Im0 Do Q EMC\n".to_string(),
        "/Figure << /MCID 6 >> BDC q 60 0 0 40 140 80 cm /Im0 Do Q EMC\n".to_string(),
        at(7, 40, 40, "Over"),
        at(8, 40, 28, "a line"),
    ];
    let kids = |kids: &str| element("P", 0, kids, "");
    let tree = [
        kids(&format!(
            "{} 1",
            element("Link", 0, &format!("0 {}", objr(70)), "")
        )),
        kids(&format!("2 {} 3", element("Link", 0, &objr(71), ""))),
        kids("4"),
        element("Figure", 0, "5", "/Alt (whole)"),
        element("Figure", 0, "6", "/Alt (a part)"),
        kids(&element(
            "Link",
            0,
            &format!("7 {} 8 {}", objr(76), objr(77)),
            "",
        )),
    ];
    let quads = |[left, foot, right, top]: [u32; 4]| {
        format!("/QuadPoints [{left} {top} {right} {top} {left} {foot} {right} {foot}]")
    };
    let annotations = [
        link([69, 198, 119, 208], &to("https://example.com/a")),
        link([64, 168, 106, 178], &to("https://example.com/under")),
        link([64, 168, 106, 178], &to("https://example.com/b")),
        link(
            [40, 138, 58, 148],
            &format!(
                "{} {}",
                to("https://example.com/c"),
                quads([40, 138, 118, 148])
            ),
        ),
        link([30, 75, 105, 125], &to("https://example.com/d")),
        link([150, 90, 180, 110], &to("https://example.com/e")),
        link([40, 38, 64, 48], &to("https://example.com/f")),
        link([40, 26, 76, 36], &to("https://example.com/f")),
    ];
    let numbers: String = (70..78).map(|number| format!("{number} 0 R ")).collect();
    let mut objects: Vec<(u32, String)> = (70u32..).zip(annotations).collect();
    objects.push((60, format!("[{numbers}]")));
    let doc = tagged(
        &[&content.concat()],
        &format!("[{}]", tree.concat()),
        &objects,
    );
    let wanted = |first: &str, images: [&str; 2]| {
        format!(
            r#"
        page 0
        p {first}
        p Two [of them](https://example.com/b)
        p [Out](https://example.com/c) of bounds
        p [[img {}]](https://example.com/d)
        img {}
        p [Over a line](https://example.com/f)
        "#,
            images[0], images[1]
        )
    };
    let warnings = [ExportWarning::LinkHoldsNoText { page: 0, index: 5 }];
    let stated = wanted(
        "[Here](https://example.com/a) or there",
        [r#""whole" 0/0/0"#, r#""a part" 0/0/1"#],
    );
    exports_with(&doc, &ExportOptions::default(), &stated, &warnings);
    let read = wanted(
        "Here [or there](https://example.com/a)",
        [r#""-" 0/0/0"#, r#""-" 0/0/1"#],
    );
    exports_with(&doc, &hidden(), &read, &warnings);
}

/// The quadrilaterals that a page's links state are read up to a number of them, the ones
/// that no reader can use among them, and a link that has more than are left is not read:
/// the page says so.
#[test]
fn a_page_s_links_are_read_over_so_many_quadrilaterals() {
    let page = "/Span << /MCID 0 >> BDC BT /C0 10 Tf 40 200 Td (Here or there) Tj ET EMC";
    let round = |quads: usize| {
        let far = format!("/QuadPoints 80 0 R {}", to("https://example.com/far"));
        let or = "/QuadPoints [70 208 82 208 70 198 82 198]";
        let or = format!("{or} {}", to("https://example.com/or"));
        let objects = [
            (60, "[70 0 R 71 0 R]".to_string()),
            (70, link([200, 198, 220, 208], &far)),
            (71, link([40, 198, 118, 208], &or)),
            // None of them is inside the link that has them.
            (80, format!("[{}]", "0 0 0 0 0 0 0 0 ".repeat(quads))),
        ];
        tagged(&[page], &element("P", 0, "0", ""), &objects)
    };
    let named = [
        ExportWarning::LinksUnread { page: 0 },
        ExportWarning::LinkHoldsNoText { page: 0, index: 0 },
    ];
    let marked = "page 0\np Here [or](https://example.com/or) there";
    exports_with(&round((1 << 16) - 1), &hidden(), marked, &named[1..]);
    let bare = "page 0\np Here or there";
    exports_with(&round(1 << 16), &hidden(), bare, &named);
}

/// The links of a converted document are the ones its source has, round what they are
/// round there: an emphasis, a part of a heading, and a text that a line's end cuts,
/// which the page has a link on each line for; and a page of more links than are read
/// says so.
#[test]
fn a_converted_document_s_links_are_its_source_s() {
    let source = "\
# Of [links](https://example.com/links)

A [*long* one](https://example.com/long), of which there is so much that the line which holds it \
[has no room for all the words that there are in it](https://example.com/wrapped), and *so [on](#more)*.

## More
";
    let doc = markdown(source, &OpenOptions::at_page(300.0, 400.0));
    let wanted = "
        page 0
        h1 Of [links](https://example.com/links)
        p A [*long* one](https://example.com/long), of which there is so much that the line which holds it [has no room for all the words that there are in it](https://example.com/wrapped), and *so [on](page 0)*.
        h2 More
        ";
    exports(&doc, wanted);
    exports_with(&doc, &hidden(), wanted, &[]);

    let page = "/Span << /MCID 0 >> BDC BT /C0 10 Tf 40 200 Td (Here) Tj ET EMC";
    let objects = [
        (60, format!("[{}]", "70 0 R ".repeat(5000))),
        (70, link([40, 198, 64, 208], &to("https://example.com/"))),
    ];
    let doc = tagged(&[page], &element("P", 0, "0", ""), &objects);
    let wanted = "
        page 0
        p [Here](https://example.com/)
        ";
    exports_with(
        &doc,
        &hidden(),
        wanted,
        &[ExportWarning::LinksUnread { page: 0 }],
    );
}

/// A file states where a link goes once, and an export says it for each part of a text
/// that the link is round: where that takes much to say, as often as there is room for,
/// and the page with the rest is named. What takes little is always said.
#[test]
fn where_a_link_goes_is_said_as_often_as_there_is_room_for() {
    // Each time costs a mebibyte, and there is room for 64 of them.
    let long = format!("https://example.com/{}", "a".repeat((1 << 20) + 256 - 20));
    let action = format!("<< /S /URI /URI ({long}) >>");
    let page = format!(
        "/Span << /MCID 0 >> BDC BT /C0 2 Tf 20 200 Td ({}) Tj ET EMC",
        "ab".repeat(70)
    );
    // The first letter of each pair is the link's, and the last of all another's.
    let left = |pair: u32| 20.0 + 2.4 * f64::from(pair);
    let short = "<< /Type /Annot /Subtype /Link /Rect [187.3 198 188.4 204] \
                 /A << /S /URI /URI (https://example.com/) >> >>";
    let part = |target: &str, text: &str| leads(target, vec![plain(text)]);
    let exported = |annotations: &str| {
        let objects = [
            (60, format!("[{annotations} {short}]")),
            (70, action.clone()),
        ];
        let doc = tagged(&[&page], &element("P", 0, "0", ""), &objects);
        let export = doc.export(&ExportOptions::default());
        assert_eq!(export.warnings, [ExportWarning::LinksUnread { page: 0 }]);
        match &export.blocks[..] {
            [ExportBlock::PageStart { page: 0 }, ExportBlock::Paragraph { content, .. }] => {
                content.clone()
            }
            other => panic!("{} blocks", other.len()),
        }
    };

    // One link, read once and said 63 times.
    let quads = (0..70).map(|pair| {
        let (x0, x1) = (left(pair), left(pair) + 1.2);
        format!("{x0:.1} 204 {x1:.1} 204 {x0:.1} 198 {x1:.1} 198 ")
    });
    let one = format!(
        "<< /Type /Annot /Subtype /Link /Rect [0 190 300 210] /QuadPoints [{}] /A 70 0 R >>",
        quads.collect::<String>()
    );
    let said = (0..63).flat_map(|_| [part(&long, "a"), plain("b")]);
    let mut wanted: Vec<Inline> = said.collect();
    wanted.pop();
    let rest = format!("b{}a", "ab".repeat(6));
    wanted.extend([plain(&rest), part("https://example.com/", "b")]);
    assert!(exported(&one) == wanted, "as many as there is room for");

    // A link for each, which are read 64 times and never said.
    let each = (0..70).map(|pair| {
        let (x0, x1) = (left(pair), left(pair) + 1.2);
        format!("<< /Type /Annot /Subtype /Link /Rect [{x0:.1} 198 {x1:.1} 204] /A 70 0 R >> ")
    });
    let each: String = each.collect();
    assert!(exported(&each) == [plain(&"ab".repeat(70))], "none is said");
}

/// A book's Markdown is CommonMark that reads back to the headings, the lists and the
/// tables the book has, with its links, its images and what it emphasises, as every
/// other document of this suite does ([`exports_with`]); and it is that of the same
/// pages read with their tags hidden.
#[cfg(feature = "epub")]
#[test]
fn the_markdown_re_reads_to_the_same_headings_lists_and_tables() {
    let body = concat!(
        "<h1>Of lists &amp; tables</h1>",
        r#"<p>A <a href="https://example.com/a_b?c=(d)&amp;copy=1">link <b>and more</b></a>, "#,
        r##"<i>it<b>al</b>ic</i>, <b>bold</b> and 2 * 3 = 6 in <a href="#there">there</a>.</p>"##,
        r#"<p><img src="dot.png" alt="A [dot] of *colour*"/></p>"#,
        "<h2>Lists, C# and F #</h2>",
        "<ul><li>one<ul><li>under it</li><li>and beside<ol><li>numbered</li></ol></li></ul></li>",
        "<li>two</li></ul>",
        r#"<ol start="3"><li><p>three</p><p>and more of it</p></li><li><p>four</p></li></ol>"#,
        r#"<h6 id="there">There</h6>"#,
        r#"<table border="1"><tr><th rowspan="2">Kind</th><th colspan="2">How &lt;many&gt;</th></tr>"#,
        r#"<tr><th>now</th><th>then</th></tr>"#,
        r#"<tr><td>dots</td><td><p>a <b>few</b></p><p>or more</p></td>"#,
        r##"<td>as<ol start="2"><li>two</li><li><a href="#there">three</a></li></ol></td></tr></table>"##,
        "<p>The end.</p>",
    );
    let doc = book("", body, &OpenOptions::default());
    let export = doc.export(&ExportOptions::default());
    reads_back(&export);
    let written = r##"<div id="page-1"></div>

# Of lists & tables

A [link **and more**](<https://example.com/a_b?c=(d)&copy=1>), *it**al**ic*, **bold** and 2 \* 3 = 6 in [there](#page-1).

![A \[dot\] of \*colour\*](p0001-000)

## Lists, C# and F \#

- one
  - under it
  - and beside
    1. numbered
- two

3. three

   and more of it

4. four

###### There

<table>
<tr><th rowspan="2">Kind</th><th colspan="2">How &lt;many&gt;</th></tr>
<tr><th>now</th><th>then</th></tr>
<tr><td>dots</td><td><p>a <strong>few</strong></p><p>or more</p></td><td>as<ol start="2"><li>two</li><li><a href="#page-1">three</a></li></ol></td></tr>
</table>

The end.
"##;
    assert_eq!(export.markdown(), written);
    reads_back(&doc.export(&hidden()));

    // A formula is one to a reader of formulas, whatever its signs are to one of Markdown.
    let formula = concat!(
        "A <math><mi>f</mi><mo>*</mo><msub><mi>g</mi><mi>n</mi></msub>",
        "<mo>[</mo><mi>x</mi><mo>]</mo></math> here."
    );
    let first = markdown(formula, &OpenOptions::default()).export(&ExportOptions::default());
    reads_back(&first);
    let written = first.markdown();
    let (start, rest) = written.split_once("\n\n").expect("a page's start");
    assert_eq!(start, r#"<div id="page-1"></div>"#);
    let again = markdown(rest, &OpenOptions::default()).export(&ExportOptions::default());
    assert_eq!(outline(&again.blocks), outline(&first.blocks));

    // Nothing is said of a document with no page.
    let nothing = doc.export(&pages(7..9));
    assert_eq!(
        (nothing.blocks.len(), nothing.markdown()),
        (0, String::new())
    );
}

/// A text is what it is wherever Markdown would have it be something else: each
/// paragraph here is read back as the characters it is, and nothing that would have been
/// read as itself has a backslash.
#[test]
fn text_that_looks_like_markdown_stays_text() {
    // What a paragraph says, and how it is written.
    let said = [
        ("# not a heading", r"\# not a heading"),
        ("####### nor this", "####### nor this"),
        ("#hash", "#hash"),
        ("1. not an item", r"1\. not an item"),
        ("2) nor this", r"2\) nor this"),
        (
            "1984. The year is an item's number too",
            r"1984\. The year is an item's number too",
        ),
        (
            "3.5 million, and 1234567890. more",
            "3.5 million, and 1234567890. more",
        ),
        ("- not an item", r"\- not an item"),
        ("+ nor this", r"\+ nor this"),
        ("-5 and +44 20", "-5 and +44 20"),
        ("* * *", r"\* \* \*"),
        ("- - -", r"\- - -"),
        ("---", r"\---"),
        ("===", "==="),
        ("> not a quotation", r"\> not a quotation"),
        ("~~~ no code", r"\~~~ no code"),
        ("```", r"\`\`\`"),
        (
            "*no* **strong** _no_ __strong__",
            r"\*no\* \*\*strong\*\* \_no\_ \_\_strong\_\_",
        ),
        (
            "[no](link) ![no](image) [no]: one",
            r"\[no\](link) !\[no\](image) \[no\]: one",
        ),
        (
            "<b>no tag</b> <http://no.link>",
            r"\<b>no tag\</b> \<http://no.link>",
        ),
        (
            "&amp; &#35; are no signs, R&D; is not &c.",
            r"\&amp; \&#35; are no signs, R\&D; is not &c.",
        ),
        ("`no code` ``nor this``", r"\`no code\` \`\`nor this\`\`"),
        (r"a \* b\", r"a \\\* b\\"),
    ];
    // The face's encoding has a backtick at 0301 and an apostrophe at 0251 (Annex D.2).
    let operand = |text: &str| {
        let text = text
            .replace('\\', r"\\")
            .replace('(', r"\(")
            .replace(')', r"\)");
        format!("({})", text.replace('`', r"\301").replace('\'', r"\251"))
    };
    let lines = (0u32..).zip(&said);
    let lines = lines.map(|(at, (text, _))| marked(at, 5, 230 - 10 * at, &operand(text)));
    let mut content: String = lines.collect();
    content.push_str(&marked(90, 200, 220, "(Not C #)"));
    content.push_str(&marked(91, 200, 200, "(In C#)"));
    let kids: String = (0..said.len())
        .map(|at| element("P", 0, &at.to_string(), ""))
        .collect();
    let headings = element("H1", 0, "90", "") + &element("H2", 0, "91", "");
    let doc = tagged(&[&content], &format!("[{kids} {headings}]"), &[]);
    let texts = said.iter().map(|(text, _)| format!("p {text}\n"));
    let export = exports(
        &doc,
        &format!(
            "page 0\n{}h1 Not C #\nh2 In C#\n",
            texts.collect::<String>()
        ),
    );
    let written = said.iter().map(|(_, written)| format!("{written}\n\n"));
    assert_eq!(
        export.markdown(),
        format!(
            "<div id=\"page-1\"></div>\n\n{}# Not C \\#\n\n## In C#\n",
            written.collect::<String>()
        )
    );
}

/// What opens anything in CommonMark, and what comes near it.
const SYNTAX: &[&str] = &[
    "!",
    "\"",
    "#",
    "$",
    "%",
    "&",
    "'",
    "(",
    ")",
    "*",
    "+",
    ",",
    "-",
    ".",
    "/",
    ":",
    ";",
    "<",
    "=",
    ">",
    "?",
    "@",
    "[",
    "\\",
    "]",
    "^",
    "_",
    "`",
    "{",
    "|",
    "}",
    "~",
    "##",
    "######",
    "**",
    "***",
    "__",
    "``",
    "```",
    "~~~",
    "--",
    "---",
    "- - -",
    "* * *",
    "_ _ _",
    "===",
    "1.",
    "1)",
    "0.",
    "12)",
    "123456789.",
    "1234567890.",
    "[a]:",
    "[a]: b",
    "[a](b)",
    "![a](b)",
    "![",
    "](b)",
    "<b>",
    "</b>",
    "<br/>",
    "<!-- a",
    "<?a",
    "<!A>",
    "<![CDATA[",
    "<div>",
    "<a:b>",
    "<a@b.c>",
    "&amp;",
    "&#35;",
    "&#x23;",
    "&copy",
    "\\*",
    "\\\\",
    "`a`",
    "*a*",
    "**a**",
    "_a_",
    "a\\",
];

fn plain(text: &str) -> Inline {
    Inline::Text(text.to_string())
}

/// `content` as emphasis of the kind `kind`, 1 to 3.
fn stressed(kind: usize, content: Vec<Inline>) -> Inline {
    Inline::Emphasis {
        strong: kind & 1 != 0,
        emphasis: kind & 2 != 0,
        content,
    }
}

fn leads(to: &str, content: Vec<Inline>) -> Inline {
    let target = LinkTarget::Uri(to.to_string());
    Inline::Link { target, content }
}

fn picture_of(words: &str, images: &[usize]) -> ExportImage {
    let placed = images.iter().map(|image| ImagePlacement {
        page: 0,
        image: *image,
        placement: 0,
    });
    ExportImage {
        alt: Some(words.to_string()),
        placements: placed.collect(),
    }
}

fn paragraph(content: Vec<Inline>) -> ExportBlock {
    ExportBlock::Paragraph {
        content,
        provenance: Provenance::default(),
    }
}

fn heading(level: u8, content: Vec<Inline>) -> ExportBlock {
    ExportBlock::Heading {
        level,
        content,
        provenance: Provenance::default(),
    }
}

fn list(ordered: bool, start: i32, items: Vec<Vec<ExportBlock>>) -> ExportBlock {
    let items = items.into_iter().map(|blocks| ExportItem {
        blocks,
        ..ExportItem::default()
    });
    ExportBlock::List {
        ordered,
        start,
        items: items.collect(),
        inferred: false,
    }
}

/// A table of one row, of a cell for each of `cells`.
fn row(cells: Vec<Vec<ExportBlock>>) -> ExportBlock {
    let columns = cells.len();
    let cells = cells.into_iter().enumerate();
    let cells = cells.map(|(column, blocks)| ExportCell {
        row: 0,
        column,
        row_span: 1,
        col_span: 1,
        header: column == 0,
        blocks,
    });
    ExportBlock::Table {
        cells: cells.collect(),
        rows: 1,
        columns,
        inferred: false,
    }
}

fn of(blocks: Vec<ExportBlock>) -> Export {
    Export {
        blocks,
        warnings: Vec::new(),
    }
}

/// Every character and every run of them that opens anything in CommonMark is text
/// wherever a text may have it: at the start of a paragraph, a heading, an item and a
/// cell, at their ends and between, in each emphasis and beside it, whatever stands on
/// its other side, in a link's text, an image's words, and in each of these in another.
#[test]
fn what_opens_markdown_is_text_wherever_it_stands() {
    for syntax in SYNTAX {
        for (before, after) in [
            ("", ""),
            ("", " a"),
            ("", "a"),
            ("a", ""),
            ("a ", ""),
            ("a", "a"),
            ("a ", " a"),
        ] {
            let text = format!("{before}{syntax}{after}");
            let says = || vec![plain(&text)];
            let one = || paragraph(says());
            let mut blocks = vec![
                one(),
                heading(1, says()),
                list(
                    false,
                    1,
                    vec![vec![one()], vec![one(), list(true, 1, vec![vec![one()]])]],
                ),
                list(false, 1, vec![vec![list(false, 1, vec![vec![one()]])]]),
                list(
                    true,
                    7,
                    vec![vec![one(), one()], vec![heading(2, says()), one()]],
                ),
                row(vec![
                    says()
                        .into_iter()
                        .map(|part| paragraph(vec![part]))
                        .collect(),
                    vec![one(), one()],
                ]),
                ExportBlock::Image {
                    image: picture_of(&text, &[0, 1]),
                    provenance: Provenance::default(),
                },
                paragraph(vec![plain("a"), leads(&text, says()), plain("a")]),
                paragraph(vec![plain("!"), leads("a", says()), plain("(a)")]),
            ];
            for kind in 1..4 {
                for beside in ["", "a", " ", "(", "*"] {
                    blocks.push(paragraph(vec![
                        plain(beside),
                        stressed(kind, says()),
                        plain(beside),
                    ]));
                    blocks.push(paragraph(vec![
                        stressed(kind, vec![plain("a")]),
                        plain(&text),
                        stressed(kind, vec![plain("a")]),
                        plain(beside),
                    ]));
                }
                let picture = Inline::Image(picture_of(&text, &[2]));
                let inside = vec![stressed(kind, says()), plain(&text), picture];
                blocks.push(paragraph(vec![leads("a", inside.clone())]));
                blocks.push(paragraph(vec![stressed(kind, vec![leads("a", inside)])]));
            }
            reads_back(&of(blocks));
        }
    }
}

/// Lists as they are written: with no empty line where each item is a paragraph with no
/// more than lists under it that are read as such there, each item with its own number,
/// and the other marker of its kind for one straight after another or straight in a `-`.
#[test]
fn a_list_is_tight_where_it_may_be_and_is_never_read_with_another() {
    let one = |text: &str| paragraph(vec![plain(text)]);
    let bullets = |items: Vec<Vec<ExportBlock>>| list(false, 1, items);
    let written = |blocks: Vec<ExportBlock>| {
        let export = of(blocks);
        reads_back(&export);
        export.markdown()
    };
    let inner = list(
        true,
        1,
        vec![
            vec![one("c")],
            vec![one("d"), bullets(vec![vec![one("e")]])],
        ],
    );
    assert_eq!(
        written(vec![bullets(vec![
            vec![one("a"), inner],
            Vec::new(),
            vec![one("b")]
        ])]),
        "- a\n  1. c\n  2. d\n     - e\n-\n- b\n"
    );
    // One of two paragraphs, one with a list that goes on from another number, and one
    // whose list starts with nothing.
    assert_eq!(
        written(vec![bullets(vec![
            vec![one("a"), one("b")],
            vec![one("c")]
        ])]),
        "- a\n\n  b\n\n- c\n"
    );
    assert_eq!(
        written(vec![bullets(vec![vec![
            one("a"),
            list(true, 2, vec![vec![one("b")]])
        ]])]),
        "- a\n\n  2. b\n"
    );
    assert_eq!(
        written(vec![bullets(vec![vec![
            one("a"),
            bullets(vec![Vec::new(), vec![one("b")]])
        ]])]),
        "- a\n\n  -\n  - b\n"
    );
    let single = |ordered: bool, text: &str| list(ordered, 9, vec![vec![one(text)]]);
    assert_eq!(
        written(vec![
            single(false, "a"),
            single(false, "b"),
            single(false, "c"),
            single(true, "d"),
            single(true, "e"),
            one("f"),
            single(true, "g"),
        ]),
        "- a\n\n* b\n\n- c\n\n9. d\n\n9) e\n\nf\n\n9. g\n"
    );
    let nested = bullets(vec![vec![bullets(vec![vec![bullets(vec![vec![one(
        "a",
    )]])]])]]);
    assert_eq!(written(vec![nested]), "- * - a\n");

    // A number a marker has no digits for is the nearest that it has, and one an item
    // states is the one it has.
    let mut numbered = list(
        true,
        -3,
        vec![vec![one("a")], vec![one("b")], vec![one("c")]],
    );
    if let ExportBlock::List { items, .. } = &mut numbered {
        items[1].value = Some(12);
        items[2].value = Some(i32::MAX);
    }
    assert_eq!(written(vec![numbered]), "0. a\n12. b\n999999999. c\n");
}

/// Numbers one after another, the same ones every time.
struct Dice(u64);

impl Dice {
    /// The next, below `sides`.
    fn of(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = self.0.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 40).expect("it is short") % sides
    }

    fn text(&mut self) -> String {
        const PLAIN: &[&str] = &[
            "a",
            "b",
            "word",
            "\u{E9}",
            "\u{6587}",
            "7",
            " ",
            " ",
            " ",
            "  ",
            "\n",
            "\t",
            "\u{A0}",
            "\u{2003}",
            "\u{85}",
            "\u{2028}",
            "\u{201C}",
            "\u{2014}",
            "\u{20AC}",
            "\u{301}",
            "\u{1F600}",
            "\u{200D}",
            "\u{0}",
            "\u{1B}",
            "\u{7F}",
            "\u{FFFE}",
            "\u{FEFF}",
        ];
        let parts = (0..self.of(5)).map(|_| {
            let from = if self.of(2) == 0 { PLAIN } else { SYNTAX };
            from[self.of(from.len())]
        });
        parts.collect()
    }

    fn inlines(&mut self, depth: usize, formulas: &[ExportFormula]) -> Vec<Inline> {
        let mut out = Vec::new();
        for _ in 0..1 + self.of(4) {
            let kind = self.of(if depth == 0 { 4 } else { 10 });
            out.push(match kind {
                0..=2 => plain(&self.text()),
                3 if self.of(2) == 0 => {
                    Inline::Formula(Box::new(formulas[self.of(formulas.len())].clone()))
                }
                3 => {
                    let images: Vec<usize> = (0..self.of(3)).map(|_| self.of(3)).collect();
                    Inline::Image(picture_of(&self.text(), &images))
                }
                4..=7 => stressed(1 + self.of(3), self.inlines(depth - 1, formulas)),
                _ => {
                    let target = match self.of(4) {
                        0 => LinkTarget::Page {
                            page: 4,
                            named: Some(self.text()),
                        },
                        1 => LinkTarget::Remote {
                            file: format!("a{}", self.text()),
                            page: (self.of(2) == 0).then_some(1),
                            named: (self.of(2) == 0).then(|| self.text()),
                        },
                        _ => LinkTarget::Uri(format!("a{}", self.text())),
                    };
                    Inline::Link {
                        target,
                        content: self.inlines(depth - 1, formulas),
                    }
                }
            });
        }
        out
    }

    fn blocks(&mut self, depth: usize, formulas: &[ExportFormula]) -> Vec<ExportBlock> {
        let mut out = Vec::new();
        for _ in 0..self.of(4) {
            let kind = self.of(if depth == 0 { 6 } else { 12 });
            out.push(match kind {
                0 => ExportBlock::PageStart {
                    page: u32::try_from(self.of(3)).expect("it is short"),
                },
                1 => heading(
                    u8::try_from(self.of(8)).expect("it is short"),
                    self.inlines(2, formulas),
                ),
                2..=4 => paragraph(self.inlines(3, formulas)),
                5 if self.of(2) == 0 => ExportBlock::Formula {
                    formula: Box::new(formulas[self.of(formulas.len())].clone()),
                    provenance: Provenance::default(),
                },
                5 => ExportBlock::Image {
                    image: picture_of(&self.text(), &[self.of(3)]),
                    provenance: Provenance::default(),
                },
                6..=10 => {
                    let mut items = Vec::new();
                    for _ in 0..self.of(4) {
                        items.push(ExportItem {
                            label: None,
                            value: (self.of(5) == 0).then(|| [-1, 0, 1, 5, i32::MAX][self.of(5)]),
                            blocks: self.blocks(depth - 1, formulas),
                        });
                    }
                    ExportBlock::List {
                        ordered: self.of(2) == 0,
                        start: [1, 1, 1, 0, 7, -3][self.of(6)],
                        items,
                        inferred: false,
                    }
                }
                _ => {
                    let cells = (0..1 + self.of(3)).map(|_| self.blocks(depth - 1, formulas));
                    row(cells.collect())
                }
            });
        }
        out
    }
}

/// A formula in a line and one by itself, as a document's are read.
fn some_formulas() -> Vec<ExportFormula> {
    let formulas = "<math><mi>x</mi><mo>*</mo><mi>y</mi><mo>[</mo><mn>1</mn><mo>]</mo></math>\n\n\
                    <math display=\"block\"><mi>a</mi><mo>&lt;</mo><mfrac><mi>b</mi><mi>c</mi></mfrac></math>";
    let doc = markdown(formulas, &OpenOptions::default());
    let read = doc.export(&ExportOptions::default()).blocks;
    let formulas: Vec<ExportFormula> = read
        .iter()
        .filter_map(|block| match block {
            ExportBlock::Formula { formula, .. } => Some(formula.as_ref().clone()),
            ExportBlock::Paragraph { content, .. } => match &content[..] {
                [Inline::Formula(formula)] => Some(formula.as_ref().clone()),
                other => panic!("{other:?}"),
            },
            _ => None,
        })
        .collect();
    assert_eq!(formulas.len(), 2, "{read:?}");
    formulas
}

/// Whatever a document may say, however its marks, its lists and its tables are nested,
/// its Markdown is read back as that.
#[test]
fn any_export_reads_back_as_what_it_says() {
    let formulas = some_formulas();
    let mut dice = Dice(0);
    for _ in 0..2_000 {
        reads_back(&of(dice.blocks(3, &formulas)));
    }
}

/// A document of several sections, whose sentences end in the ways that one does and in
/// the middle of whatever a text may be in.
const REPORT: &str = "Before any heading. There are two sentences.

# Introduction

The first sentence is plain. The second has *an emphasis. It goes on here, and ends* in the third. \
Dr. No said \u{201C}Stop!\u{201D} He did not, of course? No, [he did. And](https://example.com/so) so on.

## What is in it

- One sentence. Another of the same item.
- Nested:
  1. an inner item. It has two.
  2. and the second
- The last of them.

### Formulae

A formula <math><mi>x</mi><mo>=</mo><mn>1</mn></math> stands here. And one by itself:

<math display=\"block\"><mi>y</mi><mo>=</mo><mn>2</mn></math>

## What is not

It is short.

# The end

A sentence that goes on for so long that no chunk of the small budgets has any room for it, \
however it is cut, because it is never cut at all. A short one.
";

/// What each of `chunks` is under, whether it has more than its budget, and what it says.
fn cut(chunks: &[Chunk]) -> String {
    let chunks = chunks.iter().map(|chunk| {
        let over = if chunk.oversize { " over" } else { "" };
        format!("[{}]{over}\n{}\n", chunk.headings.join(" / "), chunk.text)
    });
    chunks.collect()
}

/// Every cut is between two sentences, and the chunks say what the document does, in
/// its order: no sentence is cut, and none is left out ([`cut_well`]).
#[cfg(feature = "epub")]
#[test]
fn no_chunk_boundary_splits_a_sentence() {
    let options = OpenOptions::default();
    let documents = [
        markdown(REPORT, &options),
        markdown(NOTES, &options),
        book("", CHAPTER, &options),
    ];
    for doc in documents {
        for read in [ExportOptions::default(), hidden()] {
            let export = doc.export(&read);
            for budget in [0, 1, 20, 40, 80, 120, 300, 1_000, usize::MAX] {
                cut_well(&export, budget);
            }
        }
    }

    let doc = markdown(REPORT, &options);
    let chunks = doc
        .export(&ExportOptions::default())
        .chunks(&ChunkOptions { budget: 80 });
    let formula = |name: &str, number: u32, block: &str| {
        format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML"{block}><mi>{name}</mi><mo>=</mo><mn>{number}</mn></math>"#
        )
    };
    let wanted = format!(
        "[]
Before any heading. There are two sentences.
[Introduction]
# Introduction

The first sentence is plain. The second has *an emphasis.*
[Introduction]
*It goes on here, and ends* in the third. Dr. No said \u{201C}Stop!\u{201D}
[Introduction]
He did not, of course? No, [he did. And](<https://example.com/so>) so on.
[Introduction / What is in it]
## What is in it

- One sentence. Another of the same item.
- Nested:
[Introduction / What is in it]
- 1. an inner item. It has two.
  2. and the second

- The last of them.
[Introduction / What is in it / Formulae]
### Formulae
[Introduction / What is in it / Formulae] over
A formula {x} stands here.
[Introduction / What is in it / Formulae]
And one by itself:
[Introduction / What is in it / Formulae] over
{y}
[Introduction / What is not]
## What is not

It is short.
[The end]
# The end
[The end] over
A sentence that goes on for so long that no chunk of the small budgets has any room for it, \
however it is cut, because it is never cut at all.
[The end]
A short one.
",
        x = formula("x", 1, ""),
        y = formula("y", 2, r#" display="block""#),
    );
    assert_eq!(cut(&chunks.chunks), wanted);
}

/// A chunk has as many sentences as there is room for, whatever the budget, and one that
/// has more characters than that is one sentence and says so.
#[test]
fn every_chunk_is_within_the_budget_but_a_lone_long_sentence() {
    let said = "It rained. It rained on the town, on the river and on the hills behind them. Why? \
                Nobody knew. The rain itself did not stop to say! So it went on, as rain does.";
    let export = of(vec![paragraph(vec![plain(said)])]);
    let ends = sentence_boundaries(said);
    let sentences: Vec<&str> = ends
        .windows(2)
        .map(|at| said[at[0]..at[1]].trim())
        .collect();
    assert_eq!(sentences.len(), 6);
    for budget in 0..=said.len() + 1 {
        let mut wanted: Vec<String> = Vec::new();
        for sentence in &sentences {
            match wanted.last_mut() {
                Some(last) if last.len() + 1 + sentence.len() <= budget => {
                    last.push(' ');
                    last.push_str(sentence);
                }
                _ => wanted.push((*sentence).to_string()),
            }
        }
        let chunks = cut_well(&export, budget).chunks;
        let got: Vec<(&str, bool)> = chunks
            .iter()
            .map(|chunk| (chunk.text.as_str(), chunk.oversize))
            .collect();
        let wanted: Vec<(&str, bool)> = wanted
            .iter()
            .map(|text| (text.as_str(), text.len() > budget))
            .collect();
        assert_eq!(got, wanted, "{budget}");
    }

    // What Markdown has round a text counts, and the characters are counted, not their
    // bytes: "- **\u{C9}t\u{E9}.**" is ten of them.
    let strong = stressed(1, vec![plain("\u{C9}t\u{E9}. \u{C9}t\u{E9}.")]);
    let item = of(vec![list(false, 1, vec![vec![paragraph(vec![strong])]])]);
    let texts = |budget| -> Vec<String> {
        let chunks = cut_well(&item, budget).chunks;
        chunks.into_iter().map(|chunk| chunk.text).collect()
    };
    let one = "- **\u{C9}t\u{E9}.**";
    assert_eq!(one.chars().count(), 10);
    assert_eq!(texts(10), [one, one]);
    assert_eq!(texts(14), [one, one]);
    assert_eq!(texts(15), ["- **\u{C9}t\u{E9}. \u{C9}t\u{E9}.**"]);

    // No heading shares a chunk with what is before it, however much room there is, and
    // one with nothing under it is a chunk.
    let headed = of(vec![
        paragraph(vec![plain("a")]),
        heading(2, vec![plain("b")]),
        heading(1, vec![plain("c")]),
        paragraph(vec![plain("d")]),
        list(
            true,
            3,
            vec![
                Vec::new(),
                vec![heading(2, vec![plain("e")]), paragraph(vec![plain("f")])],
            ],
        ),
        heading(2, vec![Inline::Image(picture_of("g", &[0])), plain(" h")]),
        heading(3, vec![plain(&"long ".repeat(60))]),
    ]);
    let long = "long ".repeat(51) + "l\u{2026}";
    assert_eq!(
        cut(&cut_well(&headed, usize::MAX).chunks),
        format!(
            "[]\na\n[b]\n## b\n[c]\n# c\n\nd\n\n3.\n[c / e]\n4. ## e\n\n   f\n\
             [c / g h]\n## ![g](p0001-000) h\n[c / g h / {long}]\n### {}\n",
            "long ".repeat(60).trim_end()
        )
    );
}

/// A table is cut between rows that no cell spans, each part of it a table with the rows
/// that head it, unless those are most of what there is room for.
#[cfg(feature = "epub")]
#[test]
fn a_table_is_cut_between_rows_that_no_cell_spans() {
    let style = "table { border-collapse: collapse } th, td { border: 1px solid black } \
                 th { background: #ccc }";
    let body = concat!(
        r#"<table><tr><th rowspan="2">Kind</th><th colspan="2">Sizes</th></tr>"#,
        "<tr><th>small</th><th>large</th></tr>",
        r#"<tr><td rowspan="2">dots</td><td>1. Or 2.</td><td>3</td></tr><tr><td>4</td><td>5</td></tr>"#,
        "<tr><td>rules</td><td>6</td><td>7</td></tr>",
        "<tr><td>boxes</td><td>8</td><td>9</td></tr></table>",
        "<p>After it.</p>",
    );
    let doc = book(style, body, &OpenOptions::default());
    let head = r#"<table>
<tr><th rowspan="2">Kind</th><th colspan="2">Sizes</th></tr>
<tr><th>small</th><th>large</th></tr>
"#;
    let dots = r#"<tr><td rowspan="2">dots</td><td>1. Or 2.</td><td>3</td></tr>
<tr><td>4</td><td>5</td></tr>
"#;
    let rest = "<tr><td>rules</td><td>6</td><td>7</td></tr>
<tr><td>boxes</td><td>8</td><td>9</td></tr>
</table>

After it.";
    let end = "</table>";
    let alone = (head.len() + end.len(), head.len() + dots.len() + end.len());
    assert_eq!(alone, (115, 207));
    for read in [ExportOptions::default(), hidden()] {
        let export = doc.export(&read);
        let cut = |budget| cut(&cut_well(&export, budget).chunks);
        assert_eq!(cut(306), format!("[]\n{head}{dots}{rest}\n"));
        for budget in [250, 230] {
            let wanted = format!("[]\n{head}{dots}{end}\n[]\n{head}{rest}\n");
            assert_eq!(cut(budget), wanted, "{budget}");
        }
        // With less room than twice the head, that is in the first part alone, which it is
        // never apart from.
        for (budget, over) in [(229, ""), (207, ""), (206, " over")] {
            let wanted = format!("[]{over}\n{head}{dots}{end}\n[]\n<table>\n{rest}\n");
            assert_eq!(cut(budget), wanted, "{budget}");
        }
    }
}

/// A link that a cut is in the middle of is round what comes after it too, unless saying
/// where it goes takes more than half of what there is room for: then it is round the
/// first part of its text alone.
#[test]
fn a_link_goes_on_after_a_cut_where_there_is_room_to_say_it() {
    let to = format!("https://example.com/{}", "far/".repeat(5));
    let goes = format!("(<{to}>)");
    assert_eq!(goes.len(), 44);
    let export = of(vec![paragraph(vec![
        leads(
            &to,
            vec![
                plain("The first of it is this. The second is that. "),
                stressed(2, vec![plain("A third is here. And")]),
                plain(" the last."),
            ],
        ),
        plain(" It goes on."),
    ])]);
    let cut_at = |budget| cut(&cut_well(&export, budget).chunks);
    assert_eq!(
        cut_at(84),
        format!(
            "[]\n[The first of it is this.]{goes}\n\
             []\n[The second is that. *A third is here.*]{goes}\n\
             []\n[*And* the last.]{goes} It goes on.\n"
        )
    );
    assert_eq!(
        cut_at(83),
        format!(
            "[]\n[The first of it is this.]{goes}\n\
             []\nThe second is that. *A third is here. And* the last. It goes on.\n"
        )
    );

    // It starts with what it says, and not with the white space before that.
    let export = of(vec![paragraph(vec![
        plain("Before it."),
        leads(&to, vec![plain(" One. Two.")]),
    ])]);
    assert_eq!(
        cut(&cut_well(&export, 10).chunks),
        format!("[]\nBefore it.\n[] over\n[One.]{goes}\n[]\nTwo.\n")
    );
}

/// The characters of what `written` says, a formula's among them, but white space.
fn characters(written: &str) -> String {
    let html = tinker_pdf::markdown::to_html(written);
    let document = tinker_pdf_xml::html::parse(&html, &tinker_pdf_xml::Limits::DEFAULT);
    let texts = document.nodes().iter().filter_map(|node| match &node.data {
        NodeData::Text(text) => Some(text.chars().filter(|c| !c.is_whitespace())),
        _ => None,
    });
    texts.flatten().collect()
}

/// What the glyphs that spell `text` are drawn for: a letter for each italic one of
/// mathematics, as a converted document draws a variable where the build has a face with
/// one, and states the letter.
fn letters(text: &str) -> String {
    let letter = |c: char| match u32::from(c) {
        at @ 0x1D434..=0x1D44D => char::from_u32(at - 0x1D434 + 0x41),
        at @ 0x1D44E..=0x1D467 => char::from_u32(at - 0x1D44E + 0x61),
        _ => Some(c),
    };
    text.chars().filter_map(letter).collect()
}

/// Where a chunk is drawn: its boxes, one after another, hold each of its characters once,
/// a formula's too, and no character of any other, though they stand on one line, and its
/// pages are theirs.
#[cfg(feature = "epub")]
#[test]
fn provenance_boxes_cover_exactly_the_chunk_s_characters() {
    let content = [
        marked(0, 20, 200, "(One is here. Two is)"),
        marked(1, 20, 186, "(on two lines. Three.)"),
        marked(2, 160, 200, "(Beside it. And under)"),
        marked(3, 160, 186, "(that.)"),
    ];
    let over = marked(0, 20, 200, "(it goes on. Four.)");
    let tree = format!(
        "[{} {}]",
        element("P", 0, "0 1 << /Type /MCR /Pg 11 0 R /MCID 0 >>", ""),
        element("P", 0, "2 3", "")
    );
    let written = tagged(&[&content.concat(), &over], &tree, &[]);
    let options = OpenOptions::default();
    let documents = [
        written,
        markdown(REPORT, &options),
        book("", CHAPTER, &options),
    ];
    for doc in documents {
        let pages: Vec<_> = doc.pages().into_iter().map(|page| page.text()).collect();
        let export = doc.export(&ExportOptions::default());
        for budget in [1, 40, 200, usize::MAX] {
            for chunk in cut_well(&export, budget).chunks {
                let mut held = String::new();
                for at in &chunk.boxes {
                    let (left, foot, right, top) = at.quad.bounds();
                    for c in pages[at.page as usize]
                        .lines()
                        .iter()
                        .flat_map(|line| &line.chars)
                    {
                        let (x0, y0, x1, y1) = c.quad.bounds();
                        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                        if !c.artifact && left <= x && x <= right && foot <= y && y <= top {
                            held.push_str(&letters(c.text.trim()));
                        }
                    }
                }
                assert_eq!(characters(&chunk.text), held, "{chunk:#?}");
                let on: BTreeSet<u32> = chunk.boxes.iter().map(|at| at.page).collect();
                assert_eq!(chunk.pages, Vec::from_iter(on));
            }
        }
    }
}

/// The JSON of a document's chunks as it is written, and that of texts with every
/// character that JSON has escaped or could not have, which a reader of it has back
/// ([`cut_well`]).
#[test]
fn the_chunks_are_well_formed_json() {
    let content = marked(0, 20, 200, "(A \\(short\\) title)") + &marked(1, 20, 180, "(One. Two.)");
    let tree = format!(
        "[{} {}]",
        element("H1", 0, "0", ""),
        element("P", 0, "1", "")
    );
    let doc = tagged(&[&content], &tree, &[]);
    let export = doc.export(&ExportOptions::default());
    let wanted = r##"{"format":"tinker-pdf/chunks","version":1,"chunks":[
{"index":0,"headings":["A (short) title"],"text":"# A (short) title","oversize":false,"pages":[0],"boxes":[{"page":0,"quad":[20,209.6,88.016,209.6,20,197.6,88.016,197.6]}]},
{"index":1,"headings":["A (short) title"],"text":"One. Two.","oversize":false,"pages":[0],"boxes":[{"page":0,"quad":[20,189.6,75.356,189.6,20,177.6,75.356,177.6]}]}
]}
"##;
    assert_eq!(cut_well(&export, 22).to_json(), wanted);
    let nothing = "{\"format\":\"tinker-pdf/chunks\",\"version\":1,\"chunks\":[\n]}\n";
    assert_eq!(cut_well(&of(Vec::new()), 9).to_json(), nothing);

    let odd: String = ('\0'..='\u{A0}')
        .chain("\u{2028}\u{2029}\u{D7FF}\u{E000}\u{FFFE}\u{1F600}".chars())
        .collect();
    let export = of(vec![
        heading(1, vec![plain(&odd)]),
        paragraph(vec![plain(&odd), leads(&odd, vec![plain("a")])]),
    ]);
    for budget in [1, 400, usize::MAX] {
        cut_well(&export, budget);
    }
    assert_eq!(
        Json::of(" [ 1 , -0.5, {\"a\" :null} ] "),
        Json::List(vec![
            Json::Number(1.0),
            Json::Number(-0.5),
            Json::Object(vec![("a".into(), Json::Null)]),
        ])
    );
}

/// Whatever a document may say, however its marks, its lists and its tables are nested, its
/// chunks say it whole, whatever room they have ([`cut_well`]).
#[test]
fn any_export_is_cut_between_its_sentences() {
    let formulas = some_formulas();
    let mut dice = Dice(1);
    for _ in 0..500 {
        let export = of(dice.blocks(3, &formulas));
        for budget in [0, 12, 60, 400] {
            cut_well(&export, budget);
        }
    }
}

/// A cut costs what is cut: a table whose head is long is not said again for each of its
/// rows, nor where a link goes for each of its sentences where that is long, a title no
/// reader would take for one is not in the path of all that is under it, and a chunk is
/// found in few tries of its own length.
#[test]
fn chunks_have_no_more_than_the_export_a_few_times_over() {
    let row = |row: usize, text: &str| ExportCell {
        row,
        column: 0,
        row_span: 1,
        col_span: 1,
        header: row == 0,
        blocks: vec![paragraph(vec![plain(text)])],
    };
    let rows = 2_000;
    let cells = (1..rows).map(|at| row(at, "a"));
    let table = ExportBlock::Table {
        cells: std::iter::once(row(0, &"head ".repeat(400)))
            .chain(cells)
            .collect(),
        rows,
        columns: 1,
        inferred: false,
    };
    let lines = (0..rows).map(|_| paragraph(vec![plain("One. Two.")]));
    let title = heading(1, vec![plain(&"title ".repeat(4_000))]);
    let link = leads(&"far/".repeat(500), vec![plain(&"One. ".repeat(rows / 2))]);
    let blocks: Vec<ExportBlock> = [title, table, paragraph(vec![link])]
        .into_iter()
        .chain(lines)
        .collect();
    let export = of(blocks);
    let whole = export.markdown().len();
    for budget in [1, 100, 2_100, 5_000] {
        let chunks = cut_well(&export, budget);
        let said: usize = chunks.chunks.iter().map(|chunk| chunk.text.len()).sum();
        assert!(said < 6 * whole, "{said} of {whole} at {budget}");
    }
}

/// Every document that is committed here and says anything is exported as something, by
/// its tags and by what its pages draw, its Markdown is read back as that, and its chunks
/// are whole sentences of it, whatever room they have ([`cut_well`]): the PDFs of
/// `testdata/`, the encrypted ones with the passwords its README gives, the documents of
/// every other format beside them, and the books of `tests/epub/`.
#[cfg(feature = "full")]
#[test]
fn every_committed_fixture_and_book_round_trips() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let testdata = tests.join("../../../testdata");
    let options = OpenOptions::default();
    let mut read = 0;
    for folder in [
        testdata.clone(),
        testdata.join("formats"),
        tests.join("epub"),
    ] {
        let files = std::fs::read_dir(&folder).expect("a folder of documents");
        let files = files.map(|file| file.expect("a file").path());
        let mut files: Vec<PathBuf> = files.filter(|path| path.is_file()).collect();
        files.sort();
        for path in files {
            let name = path.file_name().expect("a name").to_string_lossy();
            let kind = path.extension().unwrap_or_default().to_string_lossy();
            let bytes = std::fs::read(&path).expect("it is read");
            let doc = match &*kind {
                "pdf" => Document::open(bytes),
                // The README beside the PDFs, and one under the books.
                "md" if folder.ends_with("formats") => Document::open_markdown(bytes, &options),
                "epub" | "cbz" | "xps" | "svg" | "html" | "fb2" | "png" => {
                    Document::open_with(bytes, &options)
                }
                _ => continue,
            };
            let doc = doc.unwrap_or_else(|why| panic!("{name}: {why}"));
            let password = match &*name {
                "encrypted-aes256.pdf" => Some("open-sesame"),
                "permissions-noprint.pdf" => Some("user"),
                _ => None,
            };
            if let Some(password) = password {
                doc.authenticate(password).expect("the README's password");
            }
            let doc = match &*kind {
                "pdf" => doc,
                _ => synthesised(&name, doc),
            };
            read += 1;
            for options in [ExportOptions::default(), hidden()] {
                let export = doc.export(&options);
                let starts = |block: &&ExportBlock| matches!(block, ExportBlock::PageStart { .. });
                let blocks = export.blocks.len() - export.blocks.iter().filter(starts).count();
                // Shapes are nothing an export has, nor is a picture that fills one, and the
                // pages of this one are no more.
                let shapes = name == "pages.xps";
                assert_eq!(blocks == 0, shapes, "{name} by {options:?}: {blocks}");
                reads_back(&export);
                for budget in [1, 200, 2_000] {
                    cut_well(&export, budget);
                }
            }
        }
    }
    assert!(read >= 22, "{read} documents are fewer than there are");
}
