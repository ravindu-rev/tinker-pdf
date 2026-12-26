//! JBIG2 (ITU-T T.88): segment headers, the MQ coder, generic regions.
//!
//! Two attacker-controlled surfaces meet here and neither is small. Clause
//! 7.2's segment header is a chain of variable-width fields where each one
//! decides how wide the next is — a referred-to count whose own encoding
//! changes above six, referred-to numbers that widen with the segment number,
//! a page association that is one byte or four, a data length that may be a
//! sentinel — so a header is a small parser in its own right. Behind it,
//! 7.4.1 and 7.4.6 hand a region 32-bit dimensions and eight signed AT offsets
//! that address pixels outside the bitmap by design.
//!
//! The first byte chooses the page dimensions and how the rest is split
//! between `/JBIG2Globals` and the image's own stream, so one corpus explores
//! the embedded organisation of Annex D.3 as well as the segments themselves.
//! Every knob is in that byte and each new one takes a higher bit, so a seed
//! written for an earlier set keeps its meaning.
//!
//! What is asserted beyond "it did not panic": a decode that *succeeded*
//! returns exactly the packed 1-bpp page its caller sized, because the render
//! path indexes that buffer by row without re-checking it, and a page one row
//! short would be read past. And a decode that *failed* is the capability
//! error rather than any other — the refusal is the whole degradation contract
//! for this codec, and a decoder that started returning something else would
//! change what the caller draws. The same bytes are decoded a second time for
//! the colours of their regions, and each pixel's is held to be one there is.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion above is **structural**: the ceiling held, the refusal was
//! the named one, and no warning was recorded twice. None of them asks
//! whether the numbers are the ones the input actually describes, so a decode
//! that is well-formed and *wrong* passes this target exactly as a correct
//! one does.
//!
//! Correctness lives in `crates/tinker-pdf/tests/jbig2.rs`, `jbig2_census.rs`
//! and `jbig2_refinement.rs`, which decode real corpus files and compare the
//! page they produce.
//!
//! This is the shape `brotli` records at length: an answer checked only
//! against other answers of the same tree, which a misreading they share
//! passes.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_filters::{
    jbig2_decode, jbig2_decode_coloured, Capability, FilterError, Jbig2Params,
};

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);

    // Kept small so a fuzzer's time goes into the parser and the coder rather
    // than into decoding a megapixel of arithmetic. The ceiling below is the
    // other half of that: a region is bounded before it allocates, and a
    // generous ceiling here would let one input spend seconds inside
    // `decode_arithmetic` and time the run out instead of exploring it.
    //
    // **These four are load-bearing since 26 September 2026 and were not
    // before.** `MAX_JBIG2_SYMBOL_PAGE_MULTIPLE` bounds one symbol against the
    // page the same call was given, so a small page here is a small symbol
    // budget rather than only a small output — which is what stopped the seed
    // `symbol-dictionary-spends-the-pixel-budget` spending 67 million decoded
    // pixels on a page of one.
    // A knob that grew the page would relax that bound as well as the buffer.
    //
    // **And the ceiling is the whole decode's budget since October 2026**:
    // `MAX_JBIG2_WORK_MULTIPLE` times the 524 288 pixels 64 KiB holds, 8 388 608
    // units of arithmetic decisions, regions, placements, copies and elements.
    // That is what stopped `symbol-dictionary-spun-past-its-marker` deciding
    // 38 730 symbols out of its coder's marker on a page of 37 by 56, which the
    // page bound admits. A larger ceiling here is a larger budget per input.
    // `work_ceiling` is left `None` so that this ceiling stays the measure:
    // the engine names the image's own pixels plus a floor for a shared
    // dictionary instead, which here would be sixteen times as much.
    let width = match knobs & 3 {
        0 => 1,
        1 => 8,
        2 => 37,
        _ => 64,
    };
    let height = match (knobs >> 2) & 3 {
        0 => 1,
        1 => 8,
        2 => 56,
        _ => 61,
    };

    // Annex D.3 puts a document's shared segments in a separate stream that
    // every image names, and the two are enumerated as one sequence. Splitting
    // the body between them reaches that seam; a split of zero leaves the
    // ordinary no-globals shape reachable, which is what most seeds are.
    let split = match (knobs >> 4) & 3 {
        0 => 0,
        1 => body.len() / 4,
        2 => body.len() / 2,
        _ => body.len(),
    };
    let (globals, own) = body.split_at(split.min(body.len()));

    let mut warnings = Vec::new();
    let params = Jbig2Params {
        globals,
        width,
        height,
        work_ceiling: None,
    };
    let ceiling = 1 << 16;
    match jbig2_decode(own, &params, ceiling, &mut warnings) {
        Ok(page) => {
            // The page is indexed by row on the render path without being
            // re-measured, so a short buffer is read past rather than noticed.
            let stride = (width as usize).div_ceil(8);
            assert_eq!(
                page.len(),
                stride * height as usize,
                "a successful decode returned a page that is not the size its \
                 caller asked for"
            );
            assert!(page.len() <= ceiling, "the output ceiling was exceeded");
        }
        Err(error) => {
            // Ruling 2 and ruling 3: the only failure this codec has is the
            // named capability, and the caller draws the placeholder for it.
            // `BadParams` would mean the API was held wrong, which no input can
            // do.
            assert_eq!(
                error,
                FilterError::Unsupported(Capability::Jbig2),
                "a JBIG2 stream failed with something other than the refusal"
            );
        }
    }

    // The warning set is closed and each variant is recorded at most once per
    // decode (the crate's contract), so a stream of a million bad segments
    // cannot turn leniency into an allocation attack.
    let mut seen = warnings.clone();
    seen.sort_by_key(|w| w.as_str());
    seen.dedup();
    assert_eq!(
        seen.len(),
        warnings.len(),
        "a warning was recorded more than once"
    );

    // The page with its regions' colours (T.88's Amendment 3): the rows are of
    // the same size, the places beside them are inside the ceiling with them,
    // and a pixel with a colour is one that is painted, in a colour of the list.
    let mut refusals = Vec::new();
    if let Ok(page) = jbig2_decode_coloured(own, &params, ceiling, &mut refusals) {
        let stride = (width as usize).div_ceil(8);
        let pixels = width as usize * height as usize;
        assert_eq!(page.rows.len(), stride * height as usize);
        assert!(page.indices.is_empty() || page.indices.len() == pixels);
        assert!(page.rows.len() + 2 * page.indices.len() <= ceiling);
        for (at, &index) in page.indices.iter().enumerate().filter(|(_, i)| **i != 0) {
            let (x, y) = (at % width as usize, at / width as usize);
            assert!(usize::from(index) <= page.colours.len(), "no such colour");
            let painted = page.rows[y * stride + x / 8] & (0x80 >> (x % 8)) != 0;
            assert!(painted, "a colour on a pixel that nothing paints");
        }
    }

    // The same bytes with the two streams the other way round. The globals are
    // read first and a page information segment in them changes what every
    // segment after it is measured against, so the order is part of the
    // parser's state rather than a detail of who supplied what.
    let swapped = Jbig2Params {
        globals: own,
        width,
        height,
        work_ceiling: None,
    };
    let mut other = Vec::new();
    let _ = jbig2_decode(globals, &swapped, ceiling, &mut other);
});
