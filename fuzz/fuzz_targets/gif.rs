//! GIF: the block walk, a variable-root LZW packed least significant bit
//! first, interlace, and the invariants the embed door trusts.
//!
//! A GIF carries **three independent sizes over one image** and none of them
//! validates the others: the logical screen, which is the canvas; the image
//! descriptor's own position and size, which may lie anywhere on or off it;
//! and the LZW stream, whose length is whatever the sub-blocks hold and whose
//! root set is sized by a byte in front of it. A hand-built fixture makes all
//! three agree. An input where a first image hangs off its screen, or a code
//! stream that defines an entry the width rule has not grown to yet, is where
//! a placement loop runs off a row.
//!
//! The control byte picks the caller's ceiling, `png`'s and `bmp`'s shape.
//!
//! What is asserted beyond "it did not panic":
//!
//! - **A decoded raster is exactly the logical screen**, in whichever layout
//!   it came back — indexed, or RGBA when a local table covered part of it.
//! - **An indexed raster never indexes past its palette**, which `gif.rs`
//!   pads to 256 entries so that this holds.
//! - **A lower ceiling never turns a refusal into a different picture.**
//! - **Every image of an animation is a screen of one size**, in three samples a
//!   pixel or four, inside the ceiling, and there are no more of them than the
//!   file has; and the first of them is the picture.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is structural; a decode that is well-formed and *wrong*
//! passes. Correctness is `crates/tinker-pdf-filters/tests/image_fixtures.rs`,
//! which holds the decoder to pixels Pillow and omggif were handed.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_filters::{
    gif_decode, gif_frame_count, gif_frames, GifError, ImagePixels, Limits,
};

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);

    let limits = Limits::new(match knobs & 3 {
        0 => 1,
        1 => 1 << 10,
        2 => 1 << 16,
        _ => 1 << 22,
    });

    if let Ok(img) = gif_decode(body, &limits) {
        assert!(img.width > 0 && img.height > 0, "a zero dimension is refused");
        let pixels = u64::from(img.width) * u64::from(img.height);
        let want = pixels * img.pixels.bytes_per_pixel() as u64;
        assert_eq!(img.pixels.data().len() as u64, want, "raster size");
        assert!(want <= limits.max_output as u64, "the ceiling was exceeded");
        match &img.pixels {
            ImagePixels::Indexed { palette, indices, .. } => {
                assert_eq!(palette.len(), 256 * 3, "the table is padded to 256");
                assert!(indices.len() as u64 == pixels);
            }
            ImagePixels::Rgba(_) => {}
            ImagePixels::Rgb(_) => panic!("a GIF is never plain RGB"),
            ImagePixels::Cmyk(_) | ImagePixels::IndexedCmyk { .. } => panic!("a GIF has no ink"),
        }

        let roomier = Limits::new(limits.max_output.saturating_mul(4).max(1 << 22));
        match gif_decode(body, &roomier) {
            Ok(again) => assert_eq!(again.pixels, img.pixels, "the ceiling changed the picture"),
            Err(e) => panic!("a roomier ceiling refused what a tighter one decoded: {e}"),
        }
    }

    match gif_decode(body, &Limits::new(1)) {
        Ok(img) => assert!(img.pixels.data().len() <= 1),
        Err(GifError::ExceedsOutputLimit { bytes, limit }) => {
            assert_eq!(limit, 1);
            assert!(bytes > 1);
        }
        Err(_) => {}
    }

    // A screen is decoded for every image, so they are smaller than the picture
    // may be, and there are at most sixty-four.
    let small = Limits::new(limits.max_output.min(1 << 16));
    let Ok(frames) = gif_frames(body, &small) else {
        return;
    };
    let shown = |pixels: &ImagePixels, at: usize| match pixels.rgba_at(at) {
        Some([_, _, _, 0]) => [0; 4],
        Some(pixel) => pixel,
        None => panic!("a screen short of a pixel"),
    };
    let (mut seen, mut size) = (0, None);
    for frame in frames.take(64) {
        seen += 1;
        let Ok(frame) = frame else { continue };
        let own = (frame.width as usize, frame.height as usize);
        assert_eq!(*size.get_or_insert(own), own, "the screen changed its size");
        let pixels = own.0 * own.1;
        assert!(4 * pixels <= small.max_output, "the ceiling was exceeded");
        let direct = matches!(frame.pixels, ImagePixels::Rgb(_) | ImagePixels::Rgba(_));
        assert!(direct, "a screen of several tables is in none of them");
        let bytes = pixels * frame.pixels.bytes_per_pixel();
        assert_eq!(frame.pixels.data().len(), bytes, "raster size");
        if seen == 1 && frame.complete {
            let still = gif_decode(body, &small).expect("the first of its images decoded");
            let same = |at| shown(&frame.pixels, at) == shown(&still.pixels, at);
            assert!((0..pixels).all(same), "the first screen is not the picture");
        }
    }
    assert!(seen <= gif_frame_count(body), "an image that is not there");
});
