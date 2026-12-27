//! WebP: the RIFF chunk walk, the `VP8X` canvas and its first `ANMF` frame,
//! VP8L's transforms, prefix codes, back-references and colour cache, and
//! VP8's key frame with the `ALPH` chunk beside it; and the lossless encoder,
//! over the pictures the decoder made.
//!
//! A lossless WebP is **a chain of images, each sized by the one before it**:
//! the header's dimensions, a colour-indexing transform that narrows the width
//! the rest are read at, predictor and colour-transform images whose sizes are
//! the width divided by a block size the stream chooses, and a meta prefix
//! image whose pixels name prefix-code groups by number. A hand-built fixture
//! keeps every one of those consistent; an input where a group number outruns
//! the groups read, a back-reference reaches before the first pixel, or a
//! packed width rounds differently from the unpacked one is where an index
//! runs off a buffer. A lossy WebP is the other shape of the same risk: a
//! frame whose size is not a whole number of macroblocks, partitions whose
//! stated lengths overrun the chunk, segment and mode trees steering the
//! dequantizer and the subblock predictors, and an `ALPH` plane decoded at
//! the frame's size by a second bitstream entirely.
//!
//! The control byte's low bits pick the caller's ceiling, `png`'s and `gif`'s
//! shape, and the bits above them the encoder's effort.
//!
//! What is asserted beyond "it did not panic":
//!
//! - **A decoded raster is exactly `width x height`**, RGB or RGBA, and a WebP
//!   is never indexed.
//! - **RGBA only when some pixel is less than opaque** — `webp.rs`'s decision
//!   that an opaque picture needs no soft mask, held on every input.
//! - **The ceiling is charged at four samples a pixel**, the RGBA every WebP
//!   decodes to before an opaque one is narrowed.
//! - **A lower ceiling never turns a refusal into a different picture.**
//! - **Every frame of an animation is a canvas of one size**, held to the first
//!   three of these, and there are no more of them than the file has; and the
//!   first of them is the picture.
//! - **What the encoder writes decodes to the picture it was given**, every
//!   channel of every pixel, whatever a stream made of it: a fuzzer's streams
//!   fill pictures with the runs, repeats, few colours and slopes that an encoder
//!   looks for.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is structural; a decode that is well-formed and *wrong*
//! passes. Correctness is `crates/tinker-pdf-filters/tests/image_fixtures.rs`,
//! which holds the lossless decoder to pixels libwebp was handed through
//! Pillow and imagecodecs and the lossy one to the pictures it was handed at a
//! stated distance, and `src/webp/vp8/tests.rs`, which holds VP8 to the WebM
//! project's published test vectors (fetched, pinned and run by CI's
//! `vp8-vectors` job) and its colour conversion to BT.601. The encoder shares
//! the decoder's reading of the format, and with it any misreading: those files
//! of other encoders are what stands against one.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_filters::{
    webp_decode, webp_encode_lossless, webp_frame_count, webp_frames, ImagePixels, Limits,
    WebpEffort, WebpError, WebpLosslessOptions, WebpSamples, WebpSource,
};

/// The most pixels the encoder is given: what it does that is no decode's work is
/// all there in a small picture, and its slowest effort takes milliseconds over
/// one.
const WRITTEN: u64 = 1 << 10;

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);

    let limits = Limits::new(match knobs & 3 {
        0 => 1,
        1 => 1 << 10,
        2 => 1 << 16,
        _ => 1 << 22,
    });

    if let Ok(img) = webp_decode(body, &limits) {
        assert!(img.width > 0 && img.height > 0, "a zero dimension is refused");
        let pixels = u64::from(img.width) * u64::from(img.height);
        let want = pixels * img.pixels.bytes_per_pixel() as u64;
        assert_eq!(img.pixels.data().len() as u64, want, "raster size");
        assert!(pixels * 4 <= limits.max_output as u64, "the ceiling was exceeded");
        match &img.pixels {
            ImagePixels::Rgba(v) => {
                assert!(
                    v.chunks_exact(4).any(|p| p[3] != 255),
                    "an opaque picture came back RGBA"
                );
            }
            ImagePixels::Rgb(_) => {}
            ImagePixels::Indexed { .. } => panic!("a WebP is never indexed"),
            ImagePixels::Cmyk(_) | ImagePixels::IndexedCmyk { .. } => panic!("a WebP has no ink"),
        }

        let roomier = Limits::new(limits.max_output.saturating_mul(4).max(1 << 22));
        match webp_decode(body, &roomier) {
            Ok(again) => assert_eq!(again.pixels, img.pixels, "the ceiling changed the picture"),
            Err(e) => panic!("a roomier ceiling refused what a tighter one decoded: {e}"),
        }

        if pixels <= WRITTEN {
            let source = WebpSource {
                width: img.width,
                height: img.height,
                samples: match &img.pixels {
                    ImagePixels::Rgba(_) => WebpSamples::Rgba,
                    _ => WebpSamples::Rgb,
                },
                stride: img.width as usize * img.pixels.bytes_per_pixel(),
                data: img.pixels.data(),
            };
            let efforts = WebpEffort::ALL;
            let options = WebpLosslessOptions {
                effort: efforts[usize::from(knobs >> 2) % efforts.len()],
                ..WebpLosslessOptions::default()
            };
            let file = webp_encode_lossless(&source, &options).expect("a picture there is");
            let again = webp_decode(&file, &roomier).expect("the encoder's own file");
            assert!(again.complete && again.warnings.is_empty());
            assert_eq!(
                again.pixels, img.pixels,
                "{options:?} wrote another picture"
            );
        }
    }

    match webp_decode(body, &Limits::new(1)) {
        Ok(_) => panic!("no WebP fits one byte: every picture is at least one pixel of four"),
        Err(WebpError::ExceedsOutputLimit { bytes, limit }) => {
            assert_eq!(limit, 1);
            assert!(bytes > 1);
        }
        Err(_) => {}
    }

    // A canvas is made for every frame, so they are smaller than the picture may
    // be, and there are at most sixty-four.
    let small = Limits::new(limits.max_output.min(1 << 16));
    let Ok(frames) = webp_frames(body, &small) else {
        return;
    };
    let shown = |pixels: &ImagePixels, at: usize| match pixels.rgba_at(at) {
        Some([_, _, _, 0]) => [0; 4],
        Some(pixel) => pixel,
        None => panic!("a canvas short of a pixel"),
    };
    let (mut seen, mut size) = (0, None);
    for frame in frames.take(64) {
        seen += 1;
        let Ok(frame) = frame else { continue };
        let own = (frame.width as usize, frame.height as usize);
        assert_eq!(*size.get_or_insert(own), own, "the canvas changed its size");
        let pixels = own.0 * own.1;
        assert!(4 * pixels <= small.max_output, "the ceiling was exceeded");
        let bytes = pixels * frame.pixels.bytes_per_pixel();
        assert_eq!(frame.pixels.data().len(), bytes, "raster size");
        let opaque = (0..pixels).all(|at| shown(&frame.pixels, at)[3] == 255);
        let direct = matches!(frame.pixels, ImagePixels::Rgb(_));
        assert_eq!(direct, opaque, "RGBA only when some pixel is less than opaque");
        if seen == 1 && frame.complete {
            let still = webp_decode(body, &small).expect("the first of its frames decoded");
            let same = |at| shown(&frame.pixels, at) == shown(&still.pixels, at);
            assert!((0..pixels).all(same), "the first canvas is not the picture");
        }
    }
    assert!(seen <= webp_frame_count(body), "a frame that is not there");
});
