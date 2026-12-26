//! One-file documents that are not PDFs (tier 5's formats row): the sniff that
//! decides a standalone SVG, a loose XHTML file or a bare image from its first
//! bytes, the routes behind it into the EPUB reader and the comic path's image
//! embedders, and the RFC 2397 `data:` URL and RFC 4648 base64 readers a loose
//! file's references go through.
//!
//! The control byte picks the **route** rather than the input. Bytes arrive as
//! they are on `0`, so the sniff itself is under test — the XML prolog walk,
//! the doctype's internal subset, the PDF-header window — and are wrapped in an
//! `<svg>` root on `1` and an XHTML `<html><body>` on `2`, because a mutator
//! that has to rediscover a root element before every iteration spends its
//! time on the sniff and never reaches the cascade or the scene. `3` hands the
//! body to the two URL readers alone. Its third bit puts a comment longer than
//! the sniff's first window in front of whichever of the first three it is, which
//! is how the walk past that window, and the asking of the PDF parser before it,
//! are reached; and its fourth has the second open be of the input in a gzip file,
//! whose checks no mutator would find.
//!
//! # What this target checks
//!
//! **That nothing panics, hangs or exhausts memory** (ruling 1) over every
//! route, and four properties beyond that:
//!
//! - **A sniffed document opens.** Nothing on these routes refuses a document
//!   the sniff recognised except a synthesised file past
//!   `MAX_SYNTHESISED_PDF`, which these inputs cannot reach: an unreadable
//!   SVG, tag soup and an undecodable picture are each a page saying so. An
//!   `Err` here is a refusal the module comment says does not exist.
//! - **What opens as a PDF is one**: a document that no report says was
//!   converted is one the COS parser reads in the same bytes.
//! - **A PDF header where the COS parser looks for one wins** (its first
//!   `MAX_HEADER_SCAN` bytes): the sniff answers `None`, so a polyglot and a
//!   PDF behind junk stay PDFs.
//! - **Opening is deterministic** — the same page count and the same warnings
//!   from the same bytes, and from the same bytes in a gzip file — which is ruling
//!   4 over the reader rather than over a rendered page.
//! - **base64 never grows**: what comes out is at most three bytes for every
//!   four characters that went in, and a `data:` URL's bytes are never more
//!   than the URL's own, so a reference cannot choose how much memory it costs.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether the page is the picture the file describes. That is
//! `crates/tinker-pdf/tests/standalone.rs`, which holds a loose XHTML file to
//! the pixels of the same file as an EPUB chapter, a bare PNG to the pixels of
//! the same file as a comic page, and the decoders to RFC 4648's and RFC
//! 2397's own examples. A bare picture is opened here and not drawn: drawing
//! it is decoding it, which the codec targets and `render_page` cover.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::standalone::{base64_decode, data_url, sniff, SNIFF_WINDOW};
use tinker_pdf::{Document, RenderOptions, Standalone};
use tinker_pdf_filters::{crc32, deflate};

/// `data` in a gzip file (RFC 1952 2.3).
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend_from_slice(&deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knob = control.first().copied().unwrap_or(0);

    let input: Vec<u8> = match knob & 3 {
        0 => body.to_vec(),
        1 => [
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"40\">".as_slice(),
            body,
            b"</svg>",
        ]
        .concat(),
        2 => [
            b"<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>".as_slice(),
            body,
            b"</body></html>",
        ]
        .concat(),
        _ => {
            if let Some(out) = base64_decode(body) {
                assert!(
                    out.len() <= body.len() / 4 * 3 + 2,
                    "{} bytes of base64 decoded to {}",
                    body.len(),
                    out.len()
                );
            }
            if let Ok(text) = core::str::from_utf8(body) {
                let url = format!("data:{text}");
                if let Some(out) = data_url(&url) {
                    assert!(out.len() <= url.len(), "a data: URL grew");
                }
            }
            return;
        }
    };

    let input = if knob & 4 != 0 {
        [b"<!--".as_slice(), &[b' '; SNIFF_WINDOW], b"-->", &input].concat()
    } else {
        input
    };

    let head = input
        .get(..input.len().min(tinker_pdf_cos::limits::MAX_HEADER_SCAN))
        .unwrap_or_default();
    let kind = sniff(&input);
    if head.windows(5).any(|w| w == b"%PDF-") {
        assert!(kind.is_none(), "a PDF header was sniffed as {kind:?}");
    }
    assert_eq!(kind, sniff(&input), "the sniff is not deterministic");
    let Some(_) = kind else {
        return;
    };

    let opened = Document::open(input.clone());
    let doc = match opened {
        Ok(doc) => doc,
        Err(error) => panic!("a sniffed document was refused: {error:?}"),
    };
    if doc.archive().is_none() {
        // What is in it is `cos_document`'s and `render_page`'s to read.
        drop(doc);
        let parsed = tinker_pdf_cos::CosDocument::open(input);
        assert!(
            parsed.is_ok(),
            "no report, and the parser reads no PDF in it"
        );
        return;
    }
    let input = if knob & 8 != 0 { gzip(&input) } else { input };
    let again = Document::open(input).expect("the same bytes refused on a second run");
    assert_eq!(doc.page_count(), again.page_count(), "the page count moved");
    let warnings = doc.archive().map(|report| report.warnings().to_vec());
    let warnings_again = again.archive().map(|report| report.warnings().to_vec());
    assert!(warnings == warnings_again, "the warnings moved");

    if let Some(page) = doc.page(0) {
        let _ = page.text();
        let _ = page.links();
        // A bare picture is not drawn here. Its page is the comic path's, and
        // drawing it is decoding it: a JPEG may declare 32 769 x 1 537 in a
        // hundred bytes, and the seconds a decoder spends on fifty million
        // pixels are `jpeg`'s and `render_page`'s to measure, not this route's.
        // What else is drawn is held to at most 256 pixels a side, for the
        // same reason: a page at its own size can be 65 535 points across,
        // past Annex C.2's 14 400, which the comic path does not clamp
        // (named in docs/features/cbz.md's refusals as owed).
        if !matches!(kind, Some(Standalone::Image(_))) {
            let (width, height) = page.size();
            let side = width.max(height).max(1.0);
            let _ = page.render(&RenderOptions {
                scale: (256.0 / side).min(0.1),
                ..RenderOptions::default()
            });
        }
    }
});
