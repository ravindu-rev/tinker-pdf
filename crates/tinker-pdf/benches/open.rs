//! The open group: a document opened from its bytes.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `open` list names these operations
//! in this order. The AES-256 file declares no unit, and criterion keeps a
//! group's throughput from one operation to the next, so it comes first.
//!
//! An operation shorter than the set's 20-300 ms window repeats its call
//! inside one iteration, as many times as land it near the window's middle
//! on the hosted runner (`docs/design/performance.md`); its unit counts every
//! call.

mod support;

use std::cell::LazyCell;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};
use support::cli::Cli;
use support::{inputs, Group, Per};
use tinker_pdf::{CountingSource, Document, RenderOptions, SliceSource};

fn open(c: &mut Criterion) {
    let image: LazyCell<Arc<[u8]>> = LazyCell::new(|| {
        inputs::store()
            .bytes("image.pdf", || inputs::image_file().to_vec())
            .into()
    });
    let small_3000 = LazyCell::new(|| small(3000));
    let small_10000 = LazyCell::new(|| small(10000));

    let mut group = Group::new(c, "open");

    // Written from the image file's own generator, not from the stored one,
    // so this operation's process writes its own input alone.
    group.operation("open the AES-256 file", |op| {
        let aes: Arc<[u8]> = inputs::store()
            .bytes("aes.pdf", || inputs::aes_file().to_vec())
            .into();
        Document::open(Arc::clone(&aes))
            .expect("the AES-256 file opens")
            .authenticate("")
            .expect("the AES-256 file authenticates with the empty password");
        op.iter(move || {
            for _ in 0..6 {
                let doc = Document::open(Arc::clone(&aes)).expect("it opens");
                doc.authenticate("").expect("the empty password opens it");
                black_box(doc.page_count());
            }
        });
    });

    group.operation("open a 3-page document", |op| {
        let text = inputs::store().bytes("three-pages.pdf", inputs::three_pages);
        op.per(Per::Bytes(text.len() as u64));
        op.iter(move || black_box(Document::open(text.clone()).expect("it opens")));
    });

    group.operation("open and count the 23 MB image file", |op| {
        op.per(Per::Bytes(100 * image.len() as u64));
        op.iter(|| {
            for _ in 0..100 {
                black_box(
                    Document::open(Arc::clone(&image))
                        .expect("it opens")
                        .page_count(),
                );
            }
        });
    });

    group.operation("every page's size, 3000 pages", |op| {
        op.per(Per::Pages(12 * 3000));
        op.iter(|| {
            for _ in 0..12 {
                black_box(every_page_size(&small_3000));
            }
        });
    });

    group.operation("every page's size, 10000 pages", |op| {
        op.per(Per::Pages(4 * 10000));
        op.iter(|| {
            for _ in 0..4 {
                black_box(every_page_size(&small_10000));
            }
        });
    });

    // The image file through the CLI, twenty-four children an iteration:
    // tier P's figure includes the process.
    group.operation("open and count the 23 MB image file, CLI", |op| {
        let image: &Arc<[u8]> = &image;
        let image_pdf = inputs::store().file("image.pdf", || image.to_vec());
        let info = Cli::new("open-image-info");
        let ran = info.clone();
        op.per(Per::Bytes(24 * image.len() as u64));
        op.iter(move || {
            for _ in 0..24 {
                info.run(&[&"info", &image_pdf]);
            }
        });
        op.after(move || {
            let pages = Document::open(Arc::clone(image))
                .expect("it opens")
                .page_count();
            assert!(
                ran.stdout().contains(&format!("  pages       {pages}\n")),
                "tpdf info counts the image file's {pages} pages"
            );
        });
    });

    // A small committed file through the CLI, held to the planning
    // baseline: ten children an iteration, so the figure a call is the
    // process's own and the iteration sits inside the window.
    group.operation("open a small file, CLI", |op| {
        let simple =
            inputs::store().bytes("simple-text.pdf", || inputs::testdata("simple-text.pdf"));
        let simple_pdf = inputs::store().file("simple-text.pdf", || simple.clone());
        let pages = Document::open(simple.clone())
            .expect("the small file opens")
            .page_count();
        assert!(pages > 0, "the small file has a page");
        let info = Cli::new("open-small-info");
        let ran = info.clone();
        op.per(Per::Bytes(10 * simple.len() as u64));
        op.iter(move || {
            for _ in 0..10 {
                info.run(&[&"info", &simple_pdf]);
            }
        });
        op.after(move || {
            assert!(
                ran.stdout().contains(&format!("  pages       {pages}\n")),
                "tpdf info opens the small file with its {pages} pages"
            );
        });
    });

    // Tier P's time to first page over a slow link (MS-08): each iteration
    // opens the fixture over a fresh counting source and renders page one,
    // and its time is that work plus the link time of what it read, at 50 ms
    // a request and 10 Mbit/s. Nothing sleeps; the counts do not vary, so the
    // link part is a constant (`streaming_open.rs` holds them).
    group.operation(
        "first page of the 60-page linearized fixture over a slow link",
        |op| {
            let fixture: Arc<[u8]> = inputs::store()
                .bytes("linearized-60.pdf", || inputs::linearized(60))
                .into();
            op.per(Per::Pages(1));
            op.iter_plus(move || {
                let source = Arc::new(CountingSource::new(SliceSource::new(fixture.to_vec())));
                let doc = Document::open_streaming(source.clone()).expect("it opens");
                black_box(
                    doc.page(0)
                        .expect("page one")
                        .render(&RenderOptions::default()),
                );
                link_time(&source)
            });
        },
    );

    // The same of a book: its directory, its package and what its first
    // chapter shows, of 24 chapters with a photograph each. The
    // planning baseline fetches the file whole.
    group.operation("first page of the 24-plate book over a slow link", |op| {
        let book: Arc<[u8]> = inputs::store()
            .bytes("plates-24.epub", || inputs::plate_book(24))
            .into();
        op.per(Per::Pages(1));
        op.iter_plus(move || {
            let source = Arc::new(CountingSource::new(SliceSource::new(book.to_vec())));
            let doc = Document::open_streaming(source.clone()).expect("it opens");
            black_box(
                doc.page(0)
                    .expect("page one")
                    .render(&RenderOptions::default()),
            );
            link_time(&source)
        });
    });

    group.finish();
}

/// What `source`'s reads cost over the slow link: 50 ms a request at
/// 10 Mbit/s.
#[cfg(not(tinker_planning_baseline))]
fn link_time(source: &CountingSource<SliceSource>) -> Duration {
    source.link_time(Duration::from_millis(50), 10_000_000)
}

/// The same link's cost on the planning baseline, whose `CountingSource`
/// counts the reads and their bytes and has no `link_time`: the reads times
/// the latency, and each byte at 800 ns, as `link_time` sums them.
#[cfg(tinker_planning_baseline)]
fn link_time(source: &CountingSource<SliceSource>) -> Duration {
    let reads = u32::try_from(source.reads()).unwrap_or(u32::MAX);
    Duration::from_millis(50)
        .saturating_mul(reads)
        .saturating_add(Duration::from_nanos(
            source.bytes_read().saturating_mul(800),
        ))
}

/// `small(pages)`, its page count asserted.
fn small(pages: u32) -> Arc<[u8]> {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes(&format!("small-{pages}.pdf"), || {
            inputs::small(pages as usize)
        })
        .into();
    let doc = Document::open(Arc::clone(&bytes)).expect("the small pages open");
    assert_eq!(doc.page_count(), pages, "the small document's pages");
    bytes
}

/// The document opened from `bytes`, and every page's size read, by index.
fn every_page_size(bytes: &Arc<[u8]>) -> f64 {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let mut area = 0.0;
    for index in 0..doc.page_count() {
        let (w, h) = doc.page(index).expect("a page").size();
        area += w * h;
    }
    area
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = open
}
criterion_main!(benches);
