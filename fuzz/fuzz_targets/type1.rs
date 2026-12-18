//! Bare Type 1: eexec decryption, charstring decryption, `/CharStrings`, and
//! the Type 1 charstring interpreter with its othersubr machinery, a
//! multiple-master program's blend othersubrs among them, at three instances.
//!
//! Two layers of a stream cipher stand between the input and the interpreter,
//! so every byte of a damaged program decrypts to *something* and the
//! interpreter sees operand streams no writer would ever emit. That is the
//! reason this format earns a target of its own rather than sharing `cff`'s.
//!
//! # What this target checks, and what it does not
//!
//! **For the reader, only that the code did not panic, hang, or exhaust
//! memory**, and that every point of an outline fitted by its hints at three
//! sizes (`Type1::hinted_outline`), or by the autohinter at three over the
//! face `FaceAnalysis::of_type1` measured once (`FaceAnalysis::fit`), is a
//! finite number of 1/64 pixels, which each fitter's answer is by
//! construction. Every other call is discarded. Both layers of the stream cipher make this worse than
//! usual, as this target's own header says: every byte of a damaged program
//! decrypts to *something*, so a wrong key yields a plausible charstring
//! rather than a failure. So a run that returned the *wrong* answer passes
//! this target exactly as a correct one does, and a green `cargo fuzz` here
//! is evidence about ruling 1 and about nothing else.
//!
//! That is worth writing down rather than leaving implied. Correctness lives
//! in `crates/tinker-pdf-font`'s own tests, which check the glyphs a Type 1
//! program produces.
//!
//! Recorded because the same shape has already cost this repository once: the
//! `brotli` target asserts only self-consistency and could not have found the
//! ring-buffer defect that a decoded-bytes comparison found immediately.
//!
//! **The converter to CFF** (`tinker_pdf_font::type1_to_cff`) is a writer
//! over the same machine, and what it answers is asserted on: it parses as a
//! CFF, holds the glyphs it names with `.notdef` first, and draws and
//! advances each Type 1 glyph it maps exactly as the reader does. That last
//! check is the converter's own, run again from outside; the reader both
//! sides are held to is this repository's, so it is evidence that the
//! conversion agrees with the reader and not that either is right.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_font::autohint::FaceAnalysis;
use tinker_pdf_font::{type1_to_cff, Cff, Outline, Segment, Type1};

/// The sizes the autohinter fits each glyph at, in 26.6 pixels an em: a
/// small text size, a large one, and a fraction of a pixel an em.
const AUTOHINTED_SIZES: [i32; 3] = [9 * 64, 48 * 64, 800];

/// Whether every point of `outline` is a finite number of 1/64 pixels.
fn on_64ths(outline: &Outline) -> bool {
    let on = |v: f64| v.is_finite() && (v * 64.0).fract() == 0.0;
    outline.segments.iter().all(|segment| match *segment {
        Segment::MoveTo { x, y } | Segment::LineTo { x, y } => on(x) && on(y),
        Segment::QuadTo { cx, cy, x, y } => on(cx) && on(cy) && on(x) && on(y),
        Segment::CurveTo {
            c1x,
            c1y,
            c2x,
            c2y,
            x,
            y,
        } => on(c1x) && on(c1y) && on(c2x) && on(c2y) && on(x) && on(y),
        Segment::Close => true,
    })
}

fuzz_target!(|data: &[u8]| {
    let Some(mut font) = Type1::parse(data) else {
        return;
    };

    // Bounded rather than driven by the program's own count, which an input
    // is free to claim is enormous.
    let count = font.glyph_count().min(64);

    for index in 0..count {
        // Name-keyed lookup is how a Type 1 glyph is actually addressed: the
        // index is not a glyph id, so the round trip is the thing to check.
        if let Some(name) = font.glyph_name(index) {
            let _ = font.glyph_for_name(name);
        }
    }
    let _ = font.glyph_for_name(b".notdef");
    let _ = font.glyph_for_name(b"");

    // The built-in encoding, which a PDF font dictionary may or may not
    // override.
    for code in [0u8, 32, 65, 127, 128, 255] {
        let _ = font.glyph_for_code(code);
    }

    // The style the font measurement API reads, which `parse` read from
    // the cleartext's `/FontBBox` and `/FontInfo` and the Private
    // dictionary's entries.
    let _ = font.style();

    // The program measured once for the autohinter, as a render measures a
    // face that carries no hints once a scope: its glyph names read as
    // characters, its reference glyphs' outlines in font units.
    let analysis = FaceAnalysis::of_type1(&font);

    for glyph in 0..count as u16 {
        // `seac`, `flex` and hint replacement all live behind `outline`;
        // `advance` is `hsbw`/`sbw` and the width-only path.
        let outline = font.outline(glyph);
        let _ = font.advance(glyph);
        // The glyph fitted by the autohinter at three sizes, whether or not
        // it declares stems, as a render would were it to declare none.
        let _ = font.declares_hints(glyph);
        if let Some(outline) = &outline {
            for ppem in AUTOHINTED_SIZES {
                if let Some(fitted) = analysis.fit(glyph, outline, ppem) {
                    assert!(
                        on_64ths(&fitted),
                        "glyph {glyph} at {ppem}/64 px: an autohinted point off the 1/64 grid"
                    );
                }
            }
        }
        // The glyph fitted by its hints at three sizes: below `BlueScale`'s
        // default size, above it, and at a fraction of a pixel an em.
        for ppem in [9.0, 48.0, 12.5] {
            if let Some(fitted) = font.hinted_outline(glyph, ppem) {
                assert!(
                    on_64ths(&fitted),
                    "glyph {glyph} at {ppem} px: a point off the 1/64 grid"
                );
            }
        }
    }

    // The conversion: refused, or a CFF of the glyphs it names drawing each
    // Type 1 glyph as the reader draws it.
    if let Ok(converted) = type1_to_cff(data) {
        let Some(cff) = Cff::parse(&converted.program) else {
            panic!(
                "the converter wrote {} bytes the CFF reader refuses",
                converted.program.len()
            );
        };
        assert_eq!(
            cff.glyph_count(),
            converted.names.len(),
            "the names it reports are the glyphs it holds"
        );
        assert_eq!(cff.glyph_name(0), Some(".notdef"), "5176's glyph 0");
        assert_eq!(converted.glyphs.len(), font.glyph_count());
        for (index, &gid) in converted.glyphs.iter().enumerate().take(64) {
            let glyph = u16::try_from(index).expect("at most 64");
            assert_eq!(
                cff.outline(gid).map(|outline| outline.segments),
                font.outline(glyph).map(|outline| outline.segments),
                "glyph {index} draws otherwise"
            );
            assert_eq!(cff.advance(gid), font.advance(glyph));
        }
        assert!(
            type1_to_cff(data) == Ok(converted),
            "the same program converted twice to different bytes"
        );
    }

    // A multiple-master program instanced at three design vectors — every
    // axis at its map's first design coordinate, at its last, and midway —
    // and at one of the wrong length, each outlined through the blend
    // othersubrs; then its default instance again.
    let _ = font.is_multiple_master();
    let _ = font.weight_vector();
    let Some(blend) = font.blend().cloned() else {
        return;
    };
    let _ = blend.is_standard();
    let low: Vec<f64> = blend
        .maps
        .iter()
        .map(|map| map.first().map_or(0.0, |point| point.0))
        .collect();
    let high: Vec<f64> = blend
        .maps
        .iter()
        .map(|map| map.last().map_or(0.0, |point| point.0))
        .collect();
    let middle: Vec<f64> = low.iter().zip(&high).map(|(a, b)| (a + b) / 2.0).collect();
    for design in [low, high, middle, Vec::new()] {
        let _ = font.instance(&design);
        let _ = font.weights();
        for glyph in 0..count as u16 {
            let _ = font.outline(glyph);
            let _ = font.advance(glyph);
        }
    }
    font.default_instance();
    let _ = font.outline(0);
});
