//! Allocations per page, by operation: the measurement A10 is settled by
//! (`docs/design/performance.md`, "The guard suite").
//!
//! A10 holds an operation over every page of a document to a flat number of
//! allocations a page. No tally sees an allocation, so this binary installs
//! `guard_support::Counting` as its global allocator, which counts each
//! allocation against the thread that made it: a test reads its own thread's
//! count, and every operation measured here runs on its caller's thread.
//! `#![forbid(unsafe_code)]` binds the library this tests and is untouched;
//! the allocator forwards every call to `System` and reads no document byte.
//!
//! Each operation runs as the CLI runs it over a whole document — the pages
//! counted, which builds the page index, then every page looked up by its
//! index and read — over a document of its own, written and opened outside the
//! count, at both of A2's sizes. A count at 4 000 pages within 1.1 times the
//! count at 1 000, a page each, is flat.

mod guard_support;
mod render_support;

use guard_support::{allocations, allocations_of, object, Counting, A2_PAGES};
use tinker_pdf::{review, Document, RenderOptions};
use tinker_pdf_cos::{font, Dict, Object};

#[global_allocator]
static COUNTING: Counting = Counting;

/// A page looked up by its index.
fn lookup(document: &Document, index: u32) {
    drop(document.page(index));
}

/// A page looked up by its index and its text read.
fn text(document: &Document, index: u32) {
    if let Some(page) = document.page(index) {
        drop(page.text());
    }
}

/// A page looked up by its index and rendered at 36 dpi.
fn render(document: &Document, index: u32) {
    if let Some(page) = document.page(index) {
        drop(page.render(&RenderOptions {
            scale: 0.5,
            ..RenderOptions::default()
        }));
    }
}

/// One operation on one page of a document, by its index.
type Operation = fn(&Document, u32);

/// The operations A10 names, as the table prints them.
const OPERATIONS: [(&str, Operation); 3] = [
    ("page lookup", lookup),
    ("text", text),
    ("render-all at 36 dpi", render),
];

/// `operation` over every page of A2's document at each size, as the CLI runs
/// it — the count, then each page by its index — and what it allocated a page.
fn per_page(name: &str, operation: Operation) -> [f64; 2] {
    let mut out = [0.0; 2];
    for (slot, &pages) in out.iter_mut().zip(A2_PAGES.iter()) {
        let document =
            Document::open(guard_support::document(0, pages)).expect("the document opens");
        let allocated = allocations_of(|| {
            let count = document.page_count();
            for index in 0..count {
                operation(&document, index);
            }
        });
        assert!(allocated > 0, "{name} at {pages} pages allocated nothing");
        *slot = allocated as f64 / pages as f64;
    }
    out
}

/// One of A10's guards: `operation`'s allocations a page at 4 000 pages within
/// 1.1 times its allocations a page at 1 000.
fn flat(guard: &str, name: &str, operation: Operation) {
    let [small, large] = per_page(name, operation);
    assert!(
        large <= 1.1 * small,
        "{name}: {large:.1} allocations a page at 4 000 pages against {small:.1} at 1 000"
    );
    println!("{guard}: RAN {name}, {small:.1} then {large:.1} allocations a page");
}

/// **A10, page lookup**: allocations O(1) per page.
#[test]
fn a10_page_lookup_allocates_a_flat_amount_per_page() {
    flat("guard-a10-lookup", "page lookup", lookup);
}

/// **A10, text**: allocations O(1) per page.
#[test]
fn a10_text_allocates_a_flat_amount_per_page() {
    flat("guard-a10-text", "text", text);
}

/// **A10, render-all at 36 dpi**: allocations O(1) per page.
#[test]
fn a10_render_all_at_36_dpi_allocates_a_flat_amount_per_page() {
    flat("guard-a10-render", "render-all at 36 dpi", render);
}

/// A standard face's width is looked up and nothing else: which face a font
/// names is told when the font is read, and not again for every glyph it shows
/// (9.6.2.2).
#[test]
fn a_standard_faces_width_allocates_nothing() {
    let document = Document::open(guard_support::document(0, 1)).expect("the document opens");
    let cos = document.cos();
    for face in ["Helvetica", "Times-BoldItalic", "Symbol", "ZapfDingbats"] {
        let mut dict = Dict::new();
        for (key, value) in [("Subtype", "Type1"), ("BaseFont", face)] {
            let value = cos.intern(value.as_bytes());
            dict.insert(cos.intern(key.as_bytes()), Object::Name(value));
        }
        let font = font::read(cos, &dict);
        let (_, exact) = font.width_of(u32::from(b'a'));
        assert!(exact, "{face} gives its own widths");
        let allocated = allocations_of(|| {
            for code in 0..256 {
                std::hint::black_box(font.width_of(code));
            }
        });
        assert_eq!(allocated, 0, "{face}: allocations over 256 codes");
    }
}

/// An annotation is read where it lies: what a listing of a page's annotations
/// allocates, or a review of them, does not grow with what an annotation holds
/// that is not handed back, however often the page lists it (Table 164).
#[test]
fn a_listing_copies_nothing_that_it_does_not_hand_back() {
    let allocated = |held: usize| {
        let entries = format!("/Private [{}]", "(kept) ".repeat(held));
        let document = guard_support::pdf(&[
            object("<< /Type /Catalog /Pages 2 0 R >>"),
            object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
            object(&format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [{}] >>",
                "4 0 R 5 0 R ".repeat(50)
            )),
            object(&format!(
                "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (A note)\n\
                 /Popup 5 0 R {entries} >>"
            )),
            object(&format!(
                "<< /Type /Annot /Subtype /Popup /Rect [0 0 90 90] /Parent 4 0 R {entries} >>"
            )),
        ]);
        let document = Document::open(document).expect("the document opens");
        let page = document.page(0).expect("a page");
        // What the document keeps of its objects is made once. A review has a
        // comment once, however often it is listed.
        assert_eq!(page.annotations().len(), 100);
        assert_eq!(review::of(&document).comments.len(), 1);
        [
            allocations_of(|| drop(std::hint::black_box(page.annotations()))),
            allocations_of(|| drop(std::hint::black_box(review::of(&document)))),
        ]
    };
    assert_eq!(allocated(1), allocated(1_000));
}

/// Prints each operation's allocations per page at 1 000 and 4 000 pages,
/// their ratio, and what text and the render allocate a page beyond their
/// lookup: the figures A10's roster entries follow, which live here and in
/// no doc (ruling 16; `docs/design/performance.md` states the rule).
#[test]
fn allocations_per_page_by_operation() {
    // The count is this thread's: one allocation made here counts once, and
    // a thousand made on another thread count nothing here.
    let one = allocations_of(|| drop(std::hint::black_box(Box::new(7_u8))));
    assert_eq!(one, 1, "an allocation counts once");
    let before = allocations();
    let spawned = std::thread::Builder::new().spawn(|| {
        for _ in 0..1_000 {
            drop(std::hint::black_box(Box::new(7_u8)));
        }
    });
    // A target with no threads, `wasm32-wasip1`, has no other thread to count.
    if let Ok(thread) = spawned {
        thread.join().expect("the thread ends");
        assert!(
            allocations() - before < 1_000,
            "another thread's allocations counted here"
        );
    }

    let mut rows = Vec::new();
    for (name, operation) in OPERATIONS {
        rows.push((name, per_page(name, operation).to_vec()));
    }

    println!(
        "{:<36} {:>12} {:>12} {:>7}",
        "allocations a page", "1 000 pages", "4 000 pages", "ratio"
    );
    for (name, per_page) in &rows {
        println!(
            "{name:<36} {:>12.1} {:>12.1} {:>7.2}",
            per_page[0],
            per_page[1],
            per_page[1] / per_page[0]
        );
    }
    let lookup = &rows[0].1;
    for (name, per_page) in &rows[1..] {
        println!(
            "{:<36} {:>12.1} {:>12.1} {:>7.2}",
            format!("{name}, beyond its lookup"),
            per_page[0] - lookup[0],
            per_page[1] - lookup[1],
            (per_page[1] - lookup[1]) / (per_page[0] - lookup[0])
        );
    }
}
