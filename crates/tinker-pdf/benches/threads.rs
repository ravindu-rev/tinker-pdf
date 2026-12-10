//! The threads group: the CLI's pool, `tpdf render --jobs`, rendering the
//! same pages on 1, 2, 4 and 8 jobs, and the facade's, `Document::render_pages`
//! with `Threads(n)`, rendering them on 1, 2, 4 and 8 threads (MS-09).
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `threads` list names these
//! operations in this order. What the group is for is the ratios between
//! them, which come from one run of one binary on one host; the 300-dpi
//! page in four bands is the render group's, beside the one-thread render it
//! is compared to there, so it is timed once.
//!
//! The input is sized into the set's 20-300 ms window by area rather than by
//! count: a page drawn to PNG through `tpdf` costs about sixteen times what a
//! quarter-size one does, so the pages are a quarter of A4 each way, and 24
//! of them, so that each of eight jobs still takes three and a ratio measures
//! how the pool scales rather than how a few pages fall between the jobs.
//! They embed their face, as the text page does, so every glyph is drawn.
//!
//! The facade's four draw the same pages and write no PNG: its walk hands
//! each page back in page order on the caller's thread, so an encode there
//! would run one page at a time beside the pool and the ratios would time
//! it. The planning baseline has no walk, and its arm draws the pages on
//! scoped threads of the caller's (`support::every_page_on`).

mod support;

use std::cell::LazyCell;
use std::hint::black_box;
use std::path::Path;

use criterion::{criterion_group, criterion_main, Criterion};
use support::cli::Cli;
use support::{every_page_on, inputs, Group, Op, Per};
use tinker_pdf::{Document, RenderOptions, RenderWarning};

/// How many pages every operation renders.
const PAGES: u32 = 24;

fn threads(c: &mut Criterion) {
    let pages = LazyCell::new(|| {
        let bytes = inputs::store().bytes(&format!("dense-quarter-{PAGES}.pdf"), || {
            inputs::dense_part(PAGES as usize, 0, 4)
        });
        let doc = Document::open(bytes.clone()).expect("the pages open");
        assert_eq!(doc.page_count(), PAGES, "the input's pages");
        let drawn = doc
            .page(0)
            .expect("a page")
            .render(&RenderOptions::at_dpi(150.0));
        assert!(
            !drawn.warnings.contains(&RenderWarning::UnreadableFont),
            "the pages' face is read: {:?}",
            drawn.warnings
        );
        assert!(
            drawn.data.iter().any(|&v| v < 128),
            "the first page inks its glyphs"
        );
        bytes
    });
    let pdf = LazyCell::new(|| {
        inputs::store().file(&format!("dense-quarter-{PAGES}.pdf"), || pages.clone())
    });
    let size = LazyCell::new(|| {
        let bitmap = Document::open(pages.clone())
            .expect("the pages open")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::at_dpi(150.0));
        (bitmap.width, bitmap.height)
    });

    let mut group = Group::new(c, "threads");

    group.operation(
        "24 quarter-size text pages to PNG at 150 dpi, 1 job, CLI",
        |op| render_on(op, &pdf, "threads-jobs-1", "1", *size),
    );
    group.operation(
        "24 quarter-size text pages to PNG at 150 dpi, 2 jobs, CLI",
        |op| render_on(op, &pdf, "threads-jobs-2", "2", *size),
    );
    group.operation(
        "24 quarter-size text pages to PNG at 150 dpi, 4 jobs, CLI",
        |op| render_on(op, &pdf, "threads-jobs-4", "4", *size),
    );
    group.operation(
        "24 quarter-size text pages to PNG at 150 dpi, 8 jobs, CLI",
        |op| render_on(op, &pdf, "threads-jobs-8", "8", *size),
    );

    let document = LazyCell::new(|| Document::open(pages.clone()).expect("the pages open"));
    group.operation("24 quarter-size text pages at 150 dpi on 1 thread", |op| {
        walk_on(op, &document, 1);
    });
    group.operation("24 quarter-size text pages at 150 dpi on 2 threads", |op| {
        walk_on(op, &document, 2);
    });
    group.operation("24 quarter-size text pages at 150 dpi on 4 threads", |op| {
        walk_on(op, &document, 4);
    });
    group.operation("24 quarter-size text pages at 150 dpi on 8 threads", |op| {
        walk_on(op, &document, 8);
    });

    group.finish();
}

/// Every page of `document` at 150 dpi on `threads` threads of the
/// facade's pool, one walk a call, once checked to draw every page.
fn walk_on<'d>(op: &mut Op<'d>, document: &'d Document, threads: usize) {
    assert_eq!(
        every_page_on(document, 150.0, threads),
        PAGES as usize,
        "every page draws on {threads} threads"
    );
    op.per(Per::Pages(u64::from(PAGES)));
    op.iter(move || black_box(every_page_on(document, 150.0, threads)));
}

/// `tpdf render` of every page of `pdf` at 150 dpi on `jobs` jobs, one
/// child a call, its run kept under `slug`; then the PNGs the last call
/// wrote, one a page, in order, each the page's `size`.
fn render_on<'d>(op: &mut Op<'d>, pdf: &'d Path, slug: &str, jobs: &'d str, size: (u32, u32)) {
    let cli = Cli::new(slug);
    let out = cli.out("png");
    let (ran, written) = (cli.clone(), out.clone());
    op.per(Per::Pages(u64::from(PAGES)));
    op.iter(move || {
        cli.run(&[
            &"render", &pdf, &"--out", &out, &"--dpi", &"150", &"--jobs", &jobs,
        ])
    });
    op.after(move || {
        let pngs = ran.pngs(&written);
        assert_eq!(pngs.len(), PAGES as usize, "a PNG a page on {jobs} jobs");
        for (at, (name, width, height)) in pngs.iter().enumerate() {
            assert_eq!(name, &format!("dense-quarter-24-{:04}.png", at + 1));
            assert_eq!((*width, *height), size, "{name} is the page at 150 dpi");
        }
    });
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = threads
}
criterion_main!(benches);
