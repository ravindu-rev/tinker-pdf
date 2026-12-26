//! A WebP file becomes an image XObject.
//!
//! [`crate::gif_embed`]'s sibling and as short, for the same reason: **a WebP
//! has no pass-through route.** Neither of its bitstreams is a `/Filter` in
//! ISO 32000-2 Table 6 — the lossless one is prefix codes over transformed
//! ARGB, not DEFLATE, and the lossy one is a VP8 key frame, not a DCT any
//! `/DCTDecode` reads — so every WebP is decoded.
//!
//! What comes back is RGB, or RGBA when any pixel is less than opaque, and
//! [`crate::raster_embed::RasterImageData`] places the alpha as an 8-bit
//! `/SMask`. A WebP is never indexed on the way out: a colour-indexing
//! transform is how the file was *compressed*, not a promise that the picture
//! fits a palette once its other transforms are undone.

use tinker_pdf_filters::{
    webp_decode, webp_frames, Limits, WebpError, WebpImage, MAX_ANIMATION_SAMPLES,
};

use crate::raster_embed::RasterImageData;

/// Reads a WebP's picture — the first frame of an animation — and prepares
/// it for embedding.
///
/// # Errors
/// Any [`WebpError`].
pub fn webp_image(bytes: &[u8], limits: &Limits) -> Result<RasterImageData, WebpError> {
    webp_decode(bytes, limits).map(prepared)
}

/// The frames of a WebP's animation after its first, each as the canvas is with
/// it ([`webp_frames`]) and prepared for embedding when it is asked for: `None`
/// for one that cannot be decoded.
///
/// There are as many as [`tinker_pdf_filters::webp_frame_count`] has beside the
/// first, or fewer where [`MAX_ANIMATION_SAMPLES`] is spent before the last, and
/// none where the canvas is too large.
pub fn webp_later_images<'a>(
    bytes: &'a [u8],
    limits: &Limits,
) -> impl Iterator<Item = Option<RasterImageData>> + 'a {
    let spent = |frame: &Result<WebpImage, WebpError>| {
        let bound = MAX_ANIMATION_SAMPLES;
        matches!(frame, Err(WebpError::TooManySamples { max, .. }) if *max == bound)
    };
    let frames = webp_frames(bytes, limits).into_iter().flatten();
    frames
        .take_while(move |frame| !spent(frame))
        .skip(1)
        .map(|frame| frame.ok().map(prepared))
}

fn prepared(image: WebpImage) -> RasterImageData {
    RasterImageData::new(
        image.width,
        image.height,
        image.pixels,
        image.complete,
        image.warnings,
    )
}
