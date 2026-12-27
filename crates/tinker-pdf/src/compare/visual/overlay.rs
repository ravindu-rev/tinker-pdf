//! The picture of a comparison ([`Page::compare_overlaid`]).
//!
//! It is as wide and as high as the two pictures are together, and each of its pixels is one of
//! three things. One that differs has the colour of what is there: the old page's where that
//! alone has something, the new one's where that alone does, and a third where both do. One that
//! does not differ is the new page's, faded. One that was left out is faded too, and bluer.
//!
//! Over them are the frames of what the two pages do not both draw, a pixel wide and round what
//! they are the frames of ([`crate::VisualOptions::objects`]).

use tinker_pdf_raster::canvas::Color;

use super::{place, Compared, VisualObjectChange, PAPER};
use crate::{Bitmap, BitmapSpace, PixelFormat};

/// The colours in which the picture of a comparison ([`crate::Page::compare_overlaid`]) has what
/// differs: red, green and blue.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, OverlayColours, VisualOptions};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// // For somebody who does not tell red from green.
/// let colours = OverlayColours { old: [213, 94, 0], new: [0, 114, 178], ..Default::default() };
/// let options = VisualOptions { colours, ..VisualOptions::default() };
/// let (_, picture) = old.compare_overlaid(&new, &options);
/// let pixels: Vec<&[u8]> = picture.data.chunks_exact(3).collect();
/// assert!(pixels.contains(&&colours.old[..]) && pixels.contains(&&colours.new[..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
        let laid = self.laid();
        let (width, height) = laid.size();
        let stride = place(width).saturating_mul(PAPER.len());
        let mut data = Vec::with_capacity(stride.saturating_mul(place(height)));
        let mut differing = Vec::new();
        for y in 0..height {
            self.differing(&laid, y, &mut differing);
            let by = differing.iter().copied().chain(std::iter::repeat(0));
            let pixels = laid.old.row(y).zip(laid.new.row(y)).zip(by);
            let start = data.len();
            for ((old, new), by) in pixels.take(place(width)) {
                data.extend(if by > 0 {
                    self.colour(old, new)
                } else {
                    [faded(new); 3]
                });
            }
            for left_out in self.left_out(&laid, y) {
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
        let mut overlay = Bitmap {
            width,
            height,
            format: PixelFormat::Rgb8,
            stride,
            data,
            warnings: Vec::new(),
            premultiplied: false,
            stats: None,
            space: BitmapSpace::Srgb,
        };
        self.frame_objects(&mut overlay, (laid.old.left, laid.old.top));
        overlay
    }

    /// Draws the frames of what the two pages do not both draw into `overlay`, in which the old
    /// page's picture is from the column and the row `from` on.
    fn frame_objects(&self, overlay: &mut Bitmap, from: (u32, u32)) {
        let colours = &self.options.colours;
        let Some(found) = &self.objects else {
            return;
        };
        for (object, [old, new]) in found.objects.changes.iter().zip(&found.places) {
            let (old_colour, new_colour) = match object.change {
                VisualObjectChange::Altered => (colours.both, colours.both),
                _ => (colours.old, colours.new),
            };
            for (sides, colour) in [(old, old_colour), (new, new_colour)] {
                let Some((left, top, right, bottom)) = *sides else {
                    continue;
                };
                // The casts hold what is past the sides of every page.
                let before = |at: f64, from: u32| {
                    ((at * self.scale).floor() as i64).saturating_add(i64::from(from) - 1)
                };
                let after = |at: f64, from: u32| {
                    ((at * self.scale).ceil() as i64).saturating_add(i64::from(from))
                };
                let sides = [
                    before(left, from.0),
                    before(top, from.1),
                    after(right, from.0),
                    after(bottom, from.1),
                ];
                frame(overlay, sides, colour);
            }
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

/// Draws a line of a pixel along the first and the last column and the first and the last row of
/// `sides`, as far as they are in `picture`.
fn frame(picture: &mut Bitmap, [left, top, right, bottom]: [i64; 4], colour: [u8; 3]) {
    let within = |at: i64, size: u32| u32::try_from(at.clamp(0, i64::from(size))).unwrap_or(0);
    let columns = within(left, picture.width)..within(right.saturating_add(1), picture.width);
    let rows = within(top, picture.height)..within(bottom.saturating_add(1), picture.height);
    for y in rows {
        let is_across = [top, bottom].contains(&i64::from(y));
        let row = place(y).saturating_mul(picture.stride);
        let mut draw = |x: u32| {
            let start = row.saturating_add(place(x).saturating_mul(PAPER.len()));
            let pixel = start..start.saturating_add(PAPER.len());
            if let Some(pixel) = picture.data.get_mut(pixel) {
                pixel.copy_from_slice(&colour);
            }
        };
        if is_across {
            columns.clone().for_each(draw);
        } else {
            let sides = [left, right].map(|x| u32::try_from(x).ok());
            let sides = sides.into_iter().flatten();
            sides.filter(|x| columns.contains(x)).for_each(&mut draw);
        }
    }
}
