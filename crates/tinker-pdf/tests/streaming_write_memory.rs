//! What is held of a document that is written as it is built, in bytes
//! (`docs/design/streaming-open.md`, *Streaming write*): what its pages share, and of each
//! page that is written a few bytes, which is all that grows with how many there are.
//!
//! `peak_memory.rs` reads what the whole process takes, which the kernel rounds by more than
//! that comes to for thousands of pages. Here the allocator counts, which is a test binary's
//! concern only, as in `svg_dash_memory.rs`: `#![forbid(unsafe_code)]` binds the library this
//! tests and is untouched, and the one `unsafe impl` below forwards every call to `std`'s own
//! `System` allocator unchanged and reads no document byte. One test, so nothing else in the
//! process allocates while it measures.

mod written_support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

use tinker_pdf::{DestKind, DocumentBuilder, ImageData, Target, WriteOptions};
use written_support::authored;

/// `System`, keeping a count of the bytes live and the most there have been.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(by: usize) {
    let now = LIVE.fetch_add(by, Ordering::SeqCst) + by;
    PEAK.fetch_max(now, Ordering::SeqCst);
}

fn shrank(by: usize) {
    LIVE.fetch_sub(by, Ordering::SeqCst);
}

// SAFETY: every method forwards its arguments unchanged to `System`, whose contract is the
// trait's; the counters are plain atomics and allocate nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract for `alloc` is `System::alloc`'s.
        let at = unsafe { System.alloc(layout) };
        if !at.is_null() {
            grew(layout.size());
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: `at` came from this allocator, which is `System`.
        unsafe { System.dealloc(at, layout) };
        shrank(layout.size());
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as `alloc`.
        let at = unsafe { System.alloc_zeroed(layout) };
        if !at.is_null() {
            grew(layout.size());
        }
        at
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: `at` and `layout` came from this allocator, which is `System`, and `size`
        // is the caller's under the same contract.
        let moved = unsafe { System.realloc(at, layout, size) };
        if !moved.is_null() {
            shrank(layout.size());
            grew(size);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A document of `pages` pages built into `sink`: each has a line of text, an image of its
/// own, and links to the page before it and to the one after, which is not there yet.
fn written<W: Write + Send + 'static>(pages: u32, sink: W) -> W {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    let builder = builder.stream_to(sink, &WriteOptions::default());
    let mut builder = builder.expect("nothing is refused");
    for page in 0..pages {
        builder.clear_image_resources();
        let samples: Vec<u8> = (0..64).map(|at| (at * page) as u8).collect();
        let image = ImageData::Gray8 {
            width: 8,
            height: 8,
            data: &samples,
        };
        assert!(builder.add_image(b"Im", &image));
        builder.add_page(200.0, 100.0, |on| {
            on.text(b"F", 12.0, 20.0, 40.0, &format!("Page {page}"));
            on.image(b"Im", 20.0, 60.0, 20.0, 20.0);
            let around = [page.saturating_sub(1), (page + 1).min(pages - 1)];
            for (index, y) in around.into_iter().zip([0.0, 20.0]) {
                let view = DestKind::Fit;
                assert!(on.link(0.0, y, 20.0, y + 10.0, &Target::Page { index, view }));
            }
        });
    }
    builder.finish().expect("the sink takes every byte")
}

/// The most bytes that are live at once while a document of `pages` pages is written, past
/// those that are before.
fn most_held(pages: u32) -> usize {
    let before = LIVE.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    written(pages, std::io::sink());
    PEAK.load(Ordering::SeqCst) - before
}

/// **What is held does not grow with the pages but by a few bytes of each**: its number, and
/// of each of its five objects where it begins. Five times the pages hold no more at once
/// than that over what a fifth of them do.
#[test]
fn a_page_that_is_written_leaves_a_few_bytes() {
    const FEW: u32 = 1_000;
    const MANY: u32 = 5_000;
    /// Four for the number and two for each object, and as much again for the nodes of the
    /// page tree and for what a list has room for past its end.
    const OF_A_PAGE: usize = 2 * (4 + 5 * 2);

    let document = authored("a document that is counted", written(40, Vec::new()));
    assert_eq!(document.page_count(), 40);
    drop(document);

    let (few, many) = (most_held(FEW), most_held(MANY));
    let more = many.saturating_sub(few);
    let kept = more / (MANY - FEW) as usize;
    println!("{few} bytes at once for {FEW} pages, {many} for {MANY}: {kept} a page");
    assert!(
        kept <= OF_A_PAGE,
        "{few} bytes at once for {FEW} pages and {many} for {MANY}, which is {kept} for each \
         page there is more, past {OF_A_PAGE}: something is kept of every page"
    );
}
