//! The picture of a comparison ([`Page::compare_overlaid`]).
//!
//! It is as wide and as high as the two pictures are together, and each of its pixels is one of
//! three things. One that differs has the colour of what is there: the old page's where that
//! alone has something, the new one's where that alone does, and a third where both do. One that
//! does not differ is the new page's, faded. One that was left out is faded too, and bluer.

use tinker_pdf_raster::canvas::Color;

use super::{on_paper, place, row, Compared, PAPER};
use crate::{Bitmap, BitmapSpace, PixelFormat};

/// The colours in which the picture of a comparison ([`crate::Page::compare_overlaid`]) has what
/// differs: red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayColours {
    /// Of what only the old page has where it is: a red by default.
    pub old: [u8; 3],
    /// Of what only the new page has where it is: a green by default.
    pub new: [u8; 3],
    /// Of where both pages have something and it is not the same: an orange by default.
    pub both: [u8; 3],
}

impl Default for OverlayColours {
    /// Those that [`crate::Comparison::annotate`] marks a deletion, an insertion and a
    /// replacement in.
    fn default() -> OverlayColours {
        OverlayColours {
            old: [217, 26, 26],
            new: [26, 153, 26],
            both: [230, 128, 0],
        }
    }
}

/// A pixel faded: its lightness, a quarter as far from white as it was.
fn faded(pixel: [u8; 3]) -> u8 {
    let [r, g, b] = pixel;
    let faded = (3 * 255 + u32::from(Color::rgb(r, g, b).luma())) / 4;
    u8::try_from(faded).unwrap_or(u8::MAX)
}

impl Compared<'_> {
    /// The picture of the comparison.
    pub(super) fn overlay(&self) -> Bitmap {
        let (width, height) = self.size();
        let [old, new] = &self.pictures;
        let stride = place(width).saturating_mul(PAPER.len());
        let mut data = Vec::with_capacity(stride.saturating_mul(place(height)));
        let mut differing = Vec::new();
        for y in 0..height {
            self.differing(y, &mut differing);
            let by = differing.iter().copied().chain(std::iter::repeat(0));
            let pixels = on_paper(row(old, y)).zip(on_paper(row(new, y))).zip(by);
            let start = data.len();
            for ((old, new), by) in pixels.take(place(width)) {
                data.extend(if by > 0 {
                    self.colour(old, new)
                } else {
                    [faded(new); 3]
                });
            }
            for left_out in self.left_out(y) {
                let byte = |x: usize| start + x * PAPER.len();
                let left_out = byte(left_out.start)..byte(left_out.end);
                let left_out = data.get_mut(left_out).unwrap_or_default();
                for pixel in left_out.chunks_exact_mut(PAPER.len()) {
                    if let [r, g, _] = pixel {
                        (*r, *g) = (*r - *r / 8, *g - *g / 8);
                    }
                }
            }
        }
        Bitmap {
            width,
            height,
            format: PixelFormat::Rgb8,
            stride,
            data,
            warnings: Vec::new(),
            premultiplied: false,
            stats: None,
            space: BitmapSpace::Srgb,
        }
    }

    /// The colour of a pixel that is `old` on the old page and another, `new`, on the new one.
    fn colour(&self, old: [u8; 3], new: [u8; 3]) -> [u8; 3] {
        let is_there = |pixel: [u8; 3]| {
            let from_white = pixel.map(|channel| u8::MAX - channel);
            from_white.iter().any(|by| *by > self.options.threshold)
        };
        let colours = &self.options.colours;
        match (is_there(old), is_there(new)) {
            (true, false) => colours.old,
            (false, true) => colours.new,
            _ => colours.both,
        }
    }
}
