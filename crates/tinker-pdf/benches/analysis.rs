//! The analysis group: what a document's pages are inferred and judged to
//! be — its text, a redaction, reading order, tables and the three
//! validators — each over the same five pages, so that each relation tier P
//! states divides by the text of the pages it read; its formulas (FT-34),
//! over five pages that hold some; what a page draws, read without its pixels
//! or from them (RC-17): the text page's box, transparency and overprint from
//! its display list, and its grey test; a page's paths as data, clustered into
//! drawings (FT-26.4); a hundred pages of tables, read, joined across the
//! pages and written out (FT-32); a hundred pages, tagged and not, exported
//! with their structure and written as Markdown and in chunks (FT-25); the
//! values of a form of a thousand fields checked for spelling (AN-26); and flat
//! forms, whose places to be filled in are found (AN-25).
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `analysis` list names these
//! operations in this order. Five pages bring the text and the inferences
//! inside the set's 20-300 ms window on the hosted runner
//! (`docs/design/performance.md`); the redaction and the validators, shorter,
//! repeat inside an iteration, their unit counting every call. The
//! mathematics, the page analysis rows, the vector data's, the tables', the
//! export's, the spelling's and the flat forms' have no target in tier P's
//! table and no run has timed them, so the design's analysis table gives their
//! window as untimed; the planning baseline, which has none of the answers,
//! reads the text of the pages of mathematics in the first one's place, renders
//! the same page in the next two's, records the paths' display list in the
//! fourth's, in the tables' infers each page's by itself and writes its text,
//! in the export's writes each page's text, in the spelling's looks up what is
//! between two spaces, and in the flat forms' reads their text.

mod support;

use std::cell::LazyCell;
use std::collections::HashSet;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use support::{inputs, Group, Op, Per};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::export::{ChunkOptions, Export, ExportBlock, ExportOptions};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::form_detect::DetectedFields;
use tinker_pdf::redact::{self, Redaction};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::spelling;
use tinker_pdf::{
    Bitmap, DisplayList, Document, FieldValue, InferenceOptions, Page, PageTables, Rect,
    RenderOptions, TableSource,
};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{
    GreyThresholds, Greyness, MathOptions, MathSource, MathZone, PageAnalysis, TableFormat,
    TableGrid, TableOptions, TableWriter, VectorOptions, VectorPage,
};
#[cfg(tinker_planning_baseline)]
use tinker_pdf::{TextFormat, TextWriter};

/// The flat forms that the tests of the detection draw
/// (`docs/design/form-detection.md`, "How it is measured, and the floor").
#[cfg(not(tinker_planning_baseline))]
#[path = "../tests/flat_form_support/mod.rs"]
mod flat_form_support;

/// The pages each operation reads.
const PAGES: usize = 5;

/// Every page's text, the denominator the group's relations divide by.
fn text_of(doc: &Document) -> usize {
    doc.pages()
        .into_iter()
        .map(|page| page.text().plain_text().len())
        .sum()
}

/// A page's formulas, read off what it draws (`Page::math`).
#[cfg(not(tinker_planning_baseline))]
fn mathematics(page: &Page) -> Vec<MathZone> {
    page.math(&MathOptions::default())
}

/// The planning baseline reads no mathematics: its arm reads the page's text,
/// all it has of the formulas.
#[cfg(tinker_planning_baseline)]
fn mathematics(page: &Page) -> String {
    page.text().plain_text()
}

/// Before its runs, every formula of every page is found and read: one at the
/// head of each of its seven paragraphs and one under it, inferred, since
/// nothing states them, and with nothing it had to tolerate.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_mathematics(doc: &Document) {
    for page in doc.pages() {
        let zones = mathematics(&page);
        assert_eq!(zones.len(), 14, "two formulas a paragraph");
        for zone in &zones {
            assert!(
                zone.source == MathSource::Inferred
                    && zone.tree.is_some()
                    && zone.warnings.is_empty(),
                "a formula read: {zone:?}"
            );
        }
    }
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_mathematics(_doc: &Document) {}

/// The analyses of the text page's list one iteration makes.
const ANALYSES: u64 = 5;

/// The grey tests of the text page one iteration makes.
const GREY_TESTS: u64 = 2;

/// The text page's box, transparency and overprint at 150 dpi, read from its
/// display list in one walk of its events (`DisplayList::analysis`).
#[cfg(not(tinker_planning_baseline))]
fn analysed(list: &DisplayList) -> PageAnalysis {
    list.analysis(&RenderOptions::at_dpi(150.0))
}

/// The planning baseline has no page analysis: its arm renders the page from
/// the same list at 150 dpi, the render the analysis is paired with.
#[cfg(tinker_planning_baseline)]
fn analysed(list: &DisplayList) -> Bitmap {
    list.render(&RenderOptions::at_dpi(150.0))
}

/// Whether the text page needs colour: drawn at 72 dpi and every pixel read
/// (`Page::greyness`), at the default thresholds.
#[cfg(not(tinker_planning_baseline))]
fn grey_test(page: &Page) -> Option<Greyness> {
    page.greyness(&RenderOptions::at_dpi(72.0), &GreyThresholds::default())
}

/// The planning baseline has no grey test: its arm draws the page at 72 dpi,
/// the render the test reads and is paired with.
#[cfg(tinker_planning_baseline)]
fn grey_test(page: &Page) -> Bitmap {
    page.render(&RenderOptions::at_dpi(72.0))
}

/// Before its runs, the text page's analysis holds what the page draws: its
/// marks are its 70 lines of glyphs, set from 36 points in and from a first
/// baseline at 806 down to a last at 47, inside the page; nothing on it is
/// transparent and nothing overprints.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_analysis(list: &DisplayList) {
    let analysis = analysed(list);
    let marks = analysis.marks.expect("the text page marks itself");
    let (x0, y0, x1, y1) = marks.points;
    assert!(
        (0.0..45.0).contains(&x0) && (200.0..=595.0).contains(&x1),
        "the lines' box across the page: {:?}",
        marks.points
    );
    assert!(
        (0.0..60.0).contains(&y0) && (800.0..=842.0).contains(&y1),
        "the lines' box down the page: {:?}",
        marks.points
    );
    assert!(!analysis.transparency, "the text page uses no transparency");
    assert!(
        !analysis.overprint.used(),
        "nothing on the text page overprints: {:?}",
        analysis.overprint
    );
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_analysis(_list: &DisplayList) {}

/// Before its runs, the grey test holds what the page draws: black glyphs on
/// white paper, grey at every coverage, so no pixel of the 595 by 842 render
/// is coloured.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_grey_test(page: &Page) {
    let greyness = grey_test(page).expect("a render is a picture");
    assert!(
        greyness.grey && greyness.coloured == 0,
        "the text page is grey: {greyness:?}"
    );
    assert_eq!(
        greyness.pixels,
        595 * 842,
        "every pixel of the render is read"
    );
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_grey_test(_page: &Page) {}

/// The paths the vector-data operation's page paints.
const PATHS: usize = 5_000;

/// The page's fills and strokes as items, and the drawings they cluster into
/// (`Page::vector_data`).
#[cfg(not(tinker_planning_baseline))]
fn path_data(page: &Page) -> VectorPage {
    page.vector_data(&VectorOptions::default())
}

/// The planning baseline hands out no path: its arm records the page's display
/// list, which reads the same paths and draws none of them.
#[cfg(tinker_planning_baseline)]
fn path_data(page: &Page) -> DisplayList {
    page.display_list()
}

/// Before its runs, the page's data is every path it paints, each an item of
/// a drawing.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_paths(page: &Page) {
    let data = path_data(page);
    assert_eq!(data.items.len(), PATHS, "an item a path");
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let drawn: usize = data
        .drawings
        .iter()
        .map(|drawing| drawing.items.len())
        .sum();
    assert_eq!(drawn, PATHS, "every item in one drawing");
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_paths(_page: &Page) {}

/// The pages of tables an iteration reads.
const TABLE_PAGES: usize = 100;

/// How much is written of a document's tables, each joined across its pages
/// and written out a page at a time in all four formats.
#[cfg(not(tinker_planning_baseline))]
fn tables_written(doc: &Document) -> usize {
    let mut writers = [
        TableFormat::Csv,
        TableFormat::Markdown,
        TableFormat::Json,
        TableFormat::Html,
    ]
    .map(TableWriter::new);
    let mut written = 0;
    for page in doc.tables(0..doc.page_count(), &TableOptions::default()) {
        for writer in &mut writers {
            writer.page(&page);
            written += writer.take().len();
        }
    }
    let rest = writers.map(|writer| writer.finish().len());
    written + rest.iter().sum::<usize>()
}

/// The planning baseline joins no table and writes none: its arm infers each
/// page's tables by itself and writes the page's text as JSON, the writing it
/// has.
#[cfg(tinker_planning_baseline)]
fn tables_written(doc: &Document) -> usize {
    let mut writer = TextWriter::new(TextFormat::Json);
    let mut written = 0;
    for page in doc.pages() {
        black_box(page.tables(TableSource::Inferred));
        writer.page(&page.text_frame(), &page.text());
        written += writer.take().len();
    }
    written + writer.finish().len()
}

/// Before its runs, the pages of tables hold the tables they were drawn with:
/// one for each run of its pages, whole, under one header.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_tables(doc: &Document) {
    let pages = doc.tables(0..doc.page_count(), &TableOptions::default());
    let tables: Vec<(usize, usize)> = pages
        .flat_map(|page| page.tables)
        .map(|table| match table.grid {
            TableGrid::Inferred(grid) => (table.parts.len(), grid.rows),
            TableGrid::Stated(_) => panic!("the pages are untagged"),
        })
        .collect();
    let whole = (
        inputs::TABLE_PAGES,
        1 + inputs::TABLE_PAGES * inputs::TABLE_ROWS,
    );
    assert_eq!(tables, [whole; TABLE_PAGES / inputs::TABLE_PAGES]);
}

/// The planning baseline joins nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_tables(_doc: &Document) {}

/// The pages of text an iteration exports.
const EXPORTED_PAGES: usize = 100;

/// The most characters of a chunk an iteration cuts: a few paragraphs.
#[cfg(not(tinker_planning_baseline))]
const CHUNK: ChunkOptions = ChunkOptions { budget: 1_000 };

/// How much is written of a document's text with its structure
/// (`Document::export`), once as Markdown and once in chunks as JSON.
#[cfg(not(tinker_planning_baseline))]
fn exported(doc: &Document) -> usize {
    let export = doc.export(&ExportOptions::default());
    export.markdown().len() + export.chunks(&CHUNK).to_json().len()
}

/// The planning baseline exports nothing: its arm writes each page's text as
/// JSON, the writing it has that says where the text is.
#[cfg(tinker_planning_baseline)]
fn exported(doc: &Document) -> usize {
    let mut writer = TextWriter::new(TextFormat::Json);
    let mut written = 0;
    for page in doc.pages() {
        writer.page(&page.text_frame(), &page.text());
        written += writer.take().len();
    }
    written + writer.finish().len()
}

/// Before its runs, the export has what each page was drawn with and nothing it
/// had to tolerate, whether the page's tags say it or how it is drawn does: its
/// start, a heading, two paragraphs, a list and a table, and no running head and
/// no number; and there are chunks enough to have cut them.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_export(doc: &Document) {
    let export: Export = doc.export(&ExportOptions::default());
    assert!(export.warnings.is_empty(), "{:?}", export.warnings);
    assert_eq!(export.blocks.len(), 6 * EXPORTED_PAGES, "six blocks a page");
    for page in export.blocks.chunks(6) {
        assert!(
            matches!(
                page,
                [
                    ExportBlock::PageStart { .. },
                    ExportBlock::Heading { level: 1, .. },
                    ExportBlock::Paragraph { .. },
                    ExportBlock::Paragraph { .. },
                    ExportBlock::List { ordered: true, .. },
                    ExportBlock::Table {
                        rows: 3,
                        columns: 3,
                        ..
                    },
                ]
            ),
            "a page as it was drawn: {page:#?}"
        );
    }
    let chunks = export.chunks(&CHUNK).chunks;
    assert!(chunks.len() >= EXPORTED_PAGES, "a chunk a heading");
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_export(_doc: &Document) {}

/// The pages of text, `tagged` or not, opened once and exported whole an
/// iteration.
fn exports(op: &mut Op<'_>, tagged: bool) {
    let kind = if tagged { "tagged" } else { "untagged" };
    let name = format!("chapters-{kind}-{EXPORTED_PAGES}.pdf");
    let written = || inputs::chapters(EXPORTED_PAGES, tagged);
    let doc =
        Document::open(inputs::store().bytes(&name, written)).expect("the pages of text open");
    holds_the_export(&doc);
    op.per(Per::Pages(EXPORTED_PAGES as u64));
    op.iter(move || black_box(exported(&doc)));
}

/// The fields of the form whose values are checked.
const FIELDS: usize = 1_000;

/// How many of the words of a form's values are none of `known`.
#[cfg(not(tinker_planning_baseline))]
fn misspelled(form: &Document, known: &HashSet<&str>) -> usize {
    let texts = spelling::of(form, known).texts;
    texts.iter().map(|text| text.words.len()).sum()
}

/// The planning baseline checks no spelling: it takes what is between two spaces for a word.
#[cfg(tinker_planning_baseline)]
fn misspelled(form: &Document, known: &HashSet<&str>) -> usize {
    let is_unknown = |word: &&str| !known.contains(word.to_lowercase().as_str());
    let words = |value: &str| value.split_whitespace().filter(is_unknown).count();
    values_of(form).iter().map(|value| words(value)).sum()
}

/// The values of a form's text fields.
fn values_of(form: &Document) -> Vec<String> {
    let fields = form.form_fields().into_iter();
    fields
        .filter_map(|field| match field.value {
            FieldValue::Text(value) => Some(value),
            _ => None,
        })
        .collect()
}

/// Before its runs, the words found are the one that every tenth field has.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_spelling(form: &Document, known: &HashSet<&str>) {
    let texts = spelling::of(form, known).texts;
    assert_eq!(texts.len(), FIELDS / 10, "every tenth field");
    for text in &texts {
        let words = text.words.iter().map(|word| &text.text[word.clone()]);
        assert_eq!(words.collect::<Vec<_>>(), [inputs::MISSPELLED]);
    }
}

/// The planning baseline finds no more than what is between two spaces.
#[cfg(tinker_planning_baseline)]
fn holds_the_spelling(_form: &Document, _known: &HashSet<&str>) {}

/// The flat forms an iteration finds the places of: each sheet in every way that
/// a box is drawn, with every turn and every script among them.
const FLAT_FORMS: usize = 24;

/// Each of them, drawn, and how many places it leaves to be filled in.
#[cfg(not(tinker_planning_baseline))]
fn drawn_forms() -> Vec<(Vec<u8>, usize)> {
    use flat_form_support::{form, CONSTRUCTIONS, SCRIPTS, SORTS};

    let draw = |at: usize| {
        let (sheet, how) = (at / CONSTRUCTIONS.len(), at % CONSTRUCTIONS.len());
        let script = SCRIPTS[(how + sheet) % SCRIPTS.len()];
        let form = form(SORTS[sheet], CONSTRUCTIONS[how], at % 4, script, at);
        (form.bytes, form.places.len())
    };
    (0..FLAT_FORMS).map(draw).collect()
}

/// The planning baseline draws no forms: a page of a report stands in each one's
/// place. A paired run reads the head's bytes from the store in place of these.
#[cfg(tinker_planning_baseline)]
fn drawn_forms() -> Vec<(Vec<u8>, usize)> {
    vec![(inputs::report(1), 0); FLAT_FORMS]
}

/// The places a page leaves to be filled in (`Page::detected_fields`).
#[cfg(not(tinker_planning_baseline))]
fn places(page: &Page) -> DetectedFields {
    page.detected_fields()
}

/// The planning baseline finds no places: its arm reads the page's text, all it
/// has of what a place is for.
#[cfg(tinker_planning_baseline)]
fn places(page: &Page) -> String {
    page.text().plain_text()
}

/// Before its runs, as many places are found on each form as its sheet has.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_forms(forms: &[Page]) {
    for (page, (_, count)) in forms.iter().zip(drawn_forms()) {
        let found = places(page);
        assert_eq!((found.fields.len(), &found.warnings[..]), (count, &[][..]));
    }
}

/// The planning baseline answers nothing to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_forms(_forms: &[Page]) {}

/// A render's pixels, as many times as an iteration draws it.
fn pixels_of(bitmap: &Bitmap, times: u64) -> Per {
    Per::Pixels(u64::from(bitmap.width) * u64::from(bitmap.height) * times)
}

fn analysis(c: &mut Criterion) {
    let report = LazyCell::new(|| {
        let report = Document::open(
            inputs::store().bytes(&format!("report-{PAGES}.pdf"), || inputs::report(PAGES)),
        )
        .expect("the report opens");
        assert_eq!(report.page_count() as usize, PAGES);
        report
    });
    // Each validator reads the claim it is given, so each runs its rules.
    let claiming = LazyCell::new(|| {
        let claiming = Document::open(
            inputs::store().bytes(&format!("claiming-{PAGES}.pdf"), || inputs::claiming(PAGES)),
        )
        .expect("the claiming file opens");
        assert_eq!(claiming.page_count() as usize, PAGES);
        assert!(claiming.validate_pdfa().flavour.is_some(), "a PDF/A claim");
        assert!(claiming.validate_pdfua().part.is_some(), "a PDF/UA claim");
        assert!(claiming.validate_pdfx().claim.is_some(), "a PDF/X claim");
        claiming
    });

    let mut group = Group::new(c, "analysis");

    group.operation("text of the 5 report pages", |op| {
        op.per(Per::Pages(PAGES as u64));
        op.iter(|| black_box(text_of(&report)));
    });

    // The rectangle over each page's running head, so every page has text
    // to cut; the editor is not saved, which is the write group's.
    group.operation("redact a rectangle on each of 5 pages", |op| {
        let report: &Document = &report;
        let head = Redaction {
            area: Rect {
                x0: 40.0,
                y0: 796.0,
                x1: 555.0,
                y1: 822.0,
            },
            mark: true,
        };
        let cut: usize = {
            let mut editor = report.editor();
            (0..PAGES as u32)
                .map(|page| {
                    redact::apply(&mut editor, page, std::slice::from_ref(&head))
                        .expect("the page exists")
                        .glyphs
                })
                .sum()
        };
        assert!(
            cut >= PAGES,
            "the redaction removed the text under it: {cut}"
        );
        op.per(Per::Pages(14 * PAGES as u64));
        op.iter(move || {
            for _ in 0..14 {
                let mut editor = report.editor();
                for page in 0..PAGES as u32 {
                    black_box(redact::apply(
                        &mut editor,
                        page,
                        std::slice::from_ref(&head),
                    ));
                }
            }
        });
    });

    group.operation("reading order inferred over 5 pages", |op| {
        let report: &Document = &report;
        let options = InferenceOptions::default();
        let pages = 0..PAGES as u32;
        assert_eq!(report.inferred_orders(pages.clone(), &options).len(), PAGES);
        op.per(Per::Pages(PAGES as u64));
        op.iter(move || black_box(report.inferred_orders(pages.clone(), &options)));
    });

    group.operation("tables inferred over 5 pages", |op| {
        assert!(
            report
                .pages()
                .into_iter()
                .all(|page| match page.tables(TableSource::Inferred) {
                    PageTables::Inferred(found) => !found.tables.is_empty(),
                    PageTables::Stated(stated) => !stated.is_empty(),
                }),
            "every report page's table is found"
        );
        op.per(Per::Pages(PAGES as u64));
        op.iter(|| {
            for page in report.pages() {
                black_box(page.tables(TableSource::Inferred));
            }
        });
    });

    group.operation("mathematics inferred over 5 pages", |op| {
        let paper = Document::open(
            inputs::store().bytes(&format!("formulas-{PAGES}.pdf"), || inputs::formulas(PAGES)),
        )
        .expect("the pages of mathematics open");
        assert_eq!(paper.page_count() as usize, PAGES);
        holds_the_mathematics(&paper);
        op.per(Per::Pages(PAGES as u64));
        op.iter(move || {
            for page in paper.pages() {
                black_box(mathematics(&page));
            }
        });
    });

    group.operation("text of the 5 claiming pages", |op| {
        op.per(Per::Pages(PAGES as u64));
        op.iter(|| black_box(text_of(&claiming)));
    });
    group.operation("PDF-A validation of 5 pages", |op| {
        op.per(Per::Pages(10 * PAGES as u64));
        op.iter(|| {
            for _ in 0..10 {
                black_box(claiming.validate_pdfa());
            }
        });
    });
    group.operation("PDF-UA validation of 5 pages", |op| {
        op.per(Per::Pages(11 * PAGES as u64));
        op.iter(|| {
            for _ in 0..11 {
                black_box(claiming.validate_pdfua());
            }
        });
    });
    group.operation("PDF-X validation of 5 pages", |op| {
        op.per(Per::Pages(22 * PAGES as u64));
        op.iter(|| {
            for _ in 0..22 {
                black_box(claiming.validate_pdfx());
            }
        });
    });

    // ---- what a page draws (RC-17) --------------------------------------

    // The render group's text page, `dense(1, 0)`, under the same stored
    // name, so a paired run's three builds read one file: its embedded
    // face's glyphs are every mark, so its box is read from their outlines.
    let text_page = LazyCell::new(|| {
        Document::open(inputs::store().bytes("dense-1.pdf", || inputs::dense(1, 0)))
            .expect("the text page opens")
            .page(0)
            .expect("a page")
    });

    // The page's display list, recorded once untimed; what is timed is the
    // walk of its events that answers the box, transparency and overprint
    // together. The planning baseline renders the page from the same list at
    // 150 dpi in its place.
    group.operation(
        "the text page's box, transparency and overprint at 150 dpi",
        |op| {
            let list = text_page.display_list();
            holds_the_analysis(&list);
            op.per(Per::Pages(ANALYSES));
            op.iter(move || {
                for _ in 0..ANALYSES {
                    black_box(analysed(&list));
                }
            });
        },
    );

    // Pixels decide the grey test, so it draws the page and reads every pixel
    // of the render; the planning baseline draws the same render in its
    // place. The unit is the render's pixels.
    group.operation("the text page's grey test at 72 dpi", |op| {
        let page: &Page = &text_page;
        holds_the_grey_test(page);
        op.per(pixels_of(
            &page.render(&RenderOptions::at_dpi(72.0)),
            GREY_TESTS,
        ));
        op.iter(move || {
            for _ in 0..GREY_TESTS {
                black_box(grey_test(page));
            }
        });
    });

    // ---- a page's paths as data (FT-26.4) -------------------------------

    // The render group's path page with twenty times the paths, since reading
    // one costs less than drawing it: 5 000 fills and strokes across an A4
    // page, each an item, and the items that meet clustered into drawings.
    group.operation("vector items and drawings of a 5000-path page", |op| {
        let paths =
            Document::open(inputs::store().bytes("paths-5000.pdf", || inputs::paths(PATHS)))
                .expect("the paths open")
                .page(0)
                .expect("a page");
        holds_the_paths(&paths);
        op.per(Per::Pages(1));
        op.iter(move || black_box(path_data(&paths)));
    });

    // ---- a document's tables (FT-32) ------------------------------------

    // Every page read once, each table joined across its four pages and
    // written out in the four formats as it ends.
    let ruled = LazyCell::new(|| {
        let name = format!("tables-{TABLE_PAGES}.pdf");
        Document::open(inputs::store().bytes(&name, || inputs::tables(TABLE_PAGES)))
            .expect("the pages of tables open")
    });
    group.operation(
        "100 pages of tables inferred, joined and written out",
        |op| {
            holds_the_tables(&ruled);
            op.per(Per::Pages(TABLE_PAGES as u64));
            op.iter(|| black_box(tables_written(&ruled)));
        },
    );

    // ---- a document's text with its structure (FT-25) --------------------

    // One document drawn twice, once with a structure tree and once without:
    // read from its tags, or from how it is drawn, then written as Markdown and
    // cut into chunks.
    group.operation(
        "100 tagged pages exported as Markdown and in chunks",
        |op| exports(op, true),
    );
    group.operation(
        "100 untagged pages exported as Markdown and in chunks",
        |op| exports(op, false),
    );

    // ---- a form's spelling (AN-26) --------------------------------------

    // The words of every value found and looked up, in a set of those the values are made of.
    group.operation(
        "the values of 1000 form fields checked for spelling",
        |op| {
            let written = || inputs::form(FIELDS);
            let form = Document::open(inputs::store().bytes("form-1000.pdf", written))
                .expect("the form opens");
            let words = inputs::WORDS.into_iter();
            let known: HashSet<&str> = words
                .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
                .collect();
            holds_the_spelling(&form, &known);
            let bytes: usize = values_of(&form).iter().map(String::len).sum();
            op.per(Per::Bytes(bytes as u64));
            op.iter(move || black_box(misspelled(&form, &known)));
        },
    );

    // ---- the places of flat forms (AN-25) --------------------------------

    group.operation("form fields detected on 24 flat forms", |op| {
        let files = inputs::store().set("flat-forms.bundle", || {
            let forms = drawn_forms().into_iter().enumerate();
            let forms = forms.map(|(at, (bytes, _))| inputs::Fixture {
                name: format!("form-{at}.pdf"),
                bytes: bytes.into(),
            });
            forms.collect()
        });
        let forms: Vec<Page> = files
            .iter()
            .map(|file| {
                let form = Document::open(file.bytes.to_vec()).expect(&file.name);
                form.page(0).expect("a page")
            })
            .collect();
        assert_eq!(forms.len(), FLAT_FORMS);
        holds_the_forms(&forms);
        op.per(Per::Pages(FLAT_FORMS as u64));
        op.iter(move || {
            for page in &forms {
                black_box(places(page));
            }
        });
    });

    group.finish();
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = analysis
}
criterion_main!(benches);
