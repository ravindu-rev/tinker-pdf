//! A GIF file becomes an image XObject.
//!
//! [`crate::bmp_embed`]'s sibling and as short, for the same reason: **a GIF
//! has no pass-through route.** Its LZW is not `/LZWDecode`'s — the root set
//! is sized by the file, the codes are packed least significant bit first
//! into 255-byte sub-blocks, and the width grows one code later — so no
//! `/Filter` in ISO 32000-2 Table 6 reads a GIF's image data, and every GIF is
//! decoded.
//!
//! What it keeps is the palette. A GIF is indexed by definition, and
//! [`crate::raster_embed::RasterImageData`] places it as `/Indexed` over the
//! table it was decoded against, with the graphic control extension's
//! transparent index as 8.9.6.4's colour-key `/Mask` — one index, one range,
//! no second image. The one GIF that cannot stay indexed is a first image
//! smaller than its screen that brings its own table, and `gif.rs` expands
//! that one to RGBA before it arrives here.

use tinker_pdf_filters::{
    gif_decode, gif_frames, GifError, GifImage, Limits, MAX_ANIMATION_SAMPLES,
};

use crate::raster_embed::RasterImageData;

/// Reads a GIF's first image and prepares it for embedding.
///
/// # Errors
/// Any [`GifError`].
pub fn gif_image(bytes: &[u8], limits: &Limits) -> Result<RasterImageData, GifError> {
    gif_decode(bytes, limits).map(prepared)
}

/// The images of a GIF after its first, each as the screen is with it
/// ([`gif_frames`]) and prepared for embedding when it is asked for: `None` for
/// one that cannot be decoded.
///
/// There are as many as [`tinker_pdf_filters::gif_frame_count`] has beside the
/// first, or fewer where [`MAX_ANIMATION_SAMPLES`] is spent before the last, and
/// none where the screen is too large to composite on.
pub fn gif_later_images<'a>(
    bytes: &'a [u8],
    limits: &Limits,
) -> impl Iterator<Item = Option<RasterImageData>> + 'a {
    let spent = |frame: &Result<GifImage, GifError>| {
        let bound = MAX_ANIMATION_SAMPLES;
        matches!(frame, Err(GifError::TooManySamples { max, .. }) if *max == bound)
    };
    let frames = gif_frames(bytes, limits).into_iter().flatten();
    frames
        .take_while(move |frame| !spent(frame))
        .skip(1)
        .map(|frame| frame.ok().map(prepared))
}

fn prepared(image: GifImage) -> RasterImageData {
    RasterImageData::new(
        image.width,
        image.height,
        image.pixels,
        image.complete,
        image.warnings,
    )
}
