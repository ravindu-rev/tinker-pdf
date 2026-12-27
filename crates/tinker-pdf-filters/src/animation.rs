//! The canvas that the images of an animated GIF and the frames of an animated
//! WebP are put on, one over another.
//!
//! What the two formats share is a rectangle put somewhere on a canvas, and
//! something done with it before the next one comes: left, filled with the
//! background, or taken back. Which of those a file says, and how a frame's
//! pixels meet the ones below, is each format's own ([`crate::gif_frames`],
//! [`crate::webp_frames`]).

use crate::ImagePixels;

/// Samples of all the frames of one animation together: four for each pixel of
/// the canvas, which every frame hands back whole, and one for each pixel of the
/// frame itself, charged before the frame is decoded.
///
/// | | Samples |
/// | --- | --- |
/// | The most any file in this repository spends | 27 450 — Pillow's two frames of 61 x 45 |
/// | Ten seconds of a 1280 x 720 screen at ten frames a second | 460 800 000 |
/// | **This cap** | **1 073 741 824** |
///
/// Sixteen of the pictures that [`crate::MAX_GIF_SAMPLES`] admits. A frame costs
/// a file a few tens of bytes and its canvas costs whatever the file says, so
/// the bound on one picture is none on a thousand of them.
///
/// **Reachable**: `the_frames_of_an_animation_are_bounded_together` builds a GIF
/// and a WebP of more small frames on a large canvas than it admits.
pub const MAX_ANIMATION_SAMPLES: u64 = 1 << 30;

/// A frame's rectangle, as much of it as is on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

/// What the frame before leaves to be done.
#[derive(Clone, Debug, Default)]
enum Disposal {
    #[default]
    Leave,
    Fill(Rect, [u8; 4]),
    Restore(Rect, Vec<u8>),
}

/// The canvas, and what the last frame on it leaves to be done.
#[derive(Clone, Debug)]
pub(crate) struct Canvas {
    width: usize,
    height: usize,
    /// Red, green, blue and alpha, not premultiplied.
    pixels: Vec<u8>,
    disposal: Disposal,
    /// Whether every pixel is what the file has there: false once a frame came
    /// short, until what it lacks is covered, filled over or taken back.
    whole: bool,
    /// Whether it was before the last frame, which its disposal makes it again.
    before: bool,
}

impl Canvas {
    /// A canvas of `background`, whose size its caller has charged.
    pub(crate) fn new(width: usize, height: usize, background: [u8; 4]) -> Canvas {
        let mut canvas = Canvas {
            width,
            height,
            pixels: vec![0; width * height * 4],
            disposal: Disposal::Leave,
            whole: true,
            before: true,
        };
        if background != [0; 4] {
            canvas.fill(canvas.rect((0, 0), (width, height)), background);
        }
        canvas
    }

    /// The rectangle of a frame at (`left`, `top`).
    pub(crate) fn rect(
        &self,
        (left, top): (usize, usize),
        (width, height): (usize, usize),
    ) -> Rect {
        Rect {
            left: left.min(self.width),
            top: top.min(self.height),
            right: left.saturating_add(width).min(self.width),
            bottom: top.saturating_add(height).min(self.height),
        }
    }

    fn covers(&self, rect: Rect) -> bool {
        (rect.left, rect.top) == (0, 0) && (rect.right, rect.bottom) == (self.width, self.height)
    }

    /// The bytes of one row of `rect`.
    fn row(&self, rect: Rect, y: usize) -> core::ops::Range<usize> {
        let at = (y * self.width + rect.left) * 4;
        at..at + (rect.right - rect.left) * 4
    }

    pub(crate) fn fill(&mut self, rect: Rect, colour: [u8; 4]) {
        for y in rect.top..rect.bottom {
            let row = self.row(rect, y);
            for pixel in self.pixels[row].chunks_exact_mut(4) {
                pixel.copy_from_slice(&colour);
            }
        }
    }

    /// Does what the frame before left to be done.
    pub(crate) fn dispose(&mut self) {
        match core::mem::take(&mut self.disposal) {
            Disposal::Leave => {}
            Disposal::Fill(rect, colour) => {
                self.fill(rect, colour);
                self.whole = self.before || self.covers(rect);
            }
            Disposal::Restore(rect, pixels) => {
                let mut rows = pixels.chunks_exact(((rect.right - rect.left) * 4).max(1));
                for y in rect.top..rect.bottom {
                    let row = self.row(rect, y);
                    if let Some(kept) = rows.next() {
                        self.pixels[row].copy_from_slice(kept);
                    }
                }
                self.whole = self.before;
            }
        }
        self.before = self.whole;
    }

    /// Has the frame that is about to be drawn in `rect` be filled over with
    /// `colour` before the next.
    pub(crate) fn fill_after(&mut self, rect: Rect, colour: [u8; 4]) {
        self.disposal = Disposal::Fill(rect, colour);
    }

    /// Has the frame that is about to be drawn in `rect` be taken back before
    /// the next, for which what is there now is kept.
    pub(crate) fn restore_after(&mut self, rect: Rect) {
        let mut pixels =
            Vec::with_capacity((rect.right - rect.left) * (rect.bottom - rect.top) * 4);
        for y in rect.top..rect.bottom {
            pixels.extend_from_slice(&self.pixels[self.row(rect, y)]);
        }
        self.disposal = Disposal::Restore(rect, pixels);
    }

    /// The pixel at (`x`, `y`), where the canvas has one.
    pub(crate) fn pixel(&mut self, x: usize, y: usize) -> Option<&mut [u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y * self.width + x) * 4;
        self.pixels.get_mut(at..)?.first_chunk_mut::<4>()
    }

    pub(crate) const fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Records the frame in `rect`: whether all of it was there, and whether it
    /// covered everything in it. One that is recorded again, now drawn, takes
    /// the place of what was said of it.
    pub(crate) fn drawn(&mut self, rect: Rect, all: bool, covering: bool) {
        self.whole = all && (self.before || covering && self.covers(rect));
    }

    /// Whether what the canvas shows is all of what the file has it show.
    pub(crate) const fn whole(&self) -> bool {
        self.whole
    }

    /// The picture: in three samples a pixel where all of it is opaque, and in
    /// four where any is not.
    pub(crate) fn picture(&self) -> ImagePixels {
        let pixels = self.pixels.chunks_exact(4);
        if pixels.clone().all(|pixel| pixel[3] == 255) {
            return ImagePixels::Rgb(pixels.flat_map(|p| [p[0], p[1], p[2]]).collect());
        }
        ImagePixels::Rgba(self.pixels.clone())
    }
}

/// What the frames of one animation have spent of what they may
/// ([`crate::Limits::animation_samples`]).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Spent(u64);

impl Spent {
    /// Charges a frame of `own` pixels on a canvas of `canvas`. The total there
    /// would be is the error, when it is past `most`.
    pub(crate) fn frame(&mut self, canvas: u64, own: u64, most: u64) -> Result<(), u64> {
        let total = canvas
            .saturating_mul(4)
            .saturating_add(own)
            .saturating_add(self.0);
        if total > most {
            return Err(total);
        }
        self.0 = total;
        Ok(())
    }
}

/// Light, as the sRGB transfer function (IEC 61966-2-1) has it of a byte, and
/// back: what a colour is mixed in where a format says to mix light.
///
/// The function's power of 2.4 is made of products and a root found by
/// Newton's method, of which every step is one that IEEE 754 rounds the same on
/// every target (ruling 4), as `powf` is not.
#[derive(Clone, Debug)]
pub(crate) struct Light {
    /// The light of each byte.
    of: [f64; 256],
    /// The light half way to the next byte, in encoded value.
    above: [f64; 255],
}

impl Light {
    pub(crate) fn new() -> Light {
        Light {
            of: core::array::from_fn(|byte| srgb_light(byte as f64 / 255.0)),
            above: core::array::from_fn(|byte| srgb_light((byte as f64 + 0.5) / 255.0)),
        }
    }

    pub(crate) fn of(&self, byte: u8) -> f64 {
        self.of[usize::from(byte)]
    }

    /// The byte whose encoded value `light` is nearest to.
    pub(crate) fn byte(&self, light: f64) -> u8 {
        self.above.partition_point(|&above| above <= light) as u8
    }
}

/// The light of an encoded value from 0 to 1.
fn srgb_light(value: f64) -> f64 {
    if value <= 0.040_45 {
        return value / 12.92;
    }
    // y^2.4 is y^2 and the fifth root of it.
    let base = (value + 0.055) / 1.055;
    let square = base * base;
    let mut root = 1.0;
    for _ in 0..32 {
        let fourth = root * root * root * root;
        root = (4.0 * root + square / fourth) / 5.0;
    }
    square * root
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gif_frame_count, gif_frames, webp_frame_count, webp_frames};
    use crate::{GifError, Limits, WebpError};

    /// **The frames of an animation are charged together**, before any of them is
    /// decoded: twenty small ones on a canvas of 4096 by 4096, a file of a few
    /// hundred bytes, are fifteen of the sixteen that [`MAX_ANIMATION_SAMPLES`]
    /// would be of the canvas alone. The error has the bound, and is the last.
    /// None of the frames can be decoded, which costs the test nothing.
    #[test]
    fn the_frames_of_an_animation_are_bounded_together() {
        let generous = Limits::new(usize::MAX);
        let one = 4 * 4096 * 4096 + 1;
        let past = (16 * one, MAX_ANIMATION_SAMPLES);

        // §18's screen without a global table, and images without one.
        let mut gif = b"GIF89a\x00\x10\x00\x10\x70\x00\x00".to_vec();
        for _ in 0..20 {
            gif.extend_from_slice(b"\x2C\0\0\0\0\x01\0\x01\0\0\x02\0");
        }
        let frames: Vec<_> = gif_frames(&gif, &generous)
            .expect("the screen fits")
            .map(|frame| frame.err())
            .collect();
        assert_eq!(frames.len(), 16);
        assert!(frames[..15]
            .iter()
            .all(|e| *e == Some(GifError::NoColourTable)));
        let (samples, max) = past;
        assert_eq!(frames[15], Some(GifError::TooManySamples { samples, max }));
        assert_eq!(gif_frame_count(&gif), 20);

        // A `VP8X` canvas, and frames of a pixel that has one transform twice.
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut out = [&kind[..], &(data.len() as u32).to_le_bytes(), data].concat();
            out.resize(out.len().next_multiple_of(2), 0);
            out
        };
        let side = [0xFF, 0x0F, 0];
        let mut body = chunk(b"VP8X", &[&[2, 0, 0, 0][..], &side, &side].concat());
        // The signature, two sizes of nought in fourteen bits each, an alpha and
        // a version in four, and then 1 and 2 in three bits, twice.
        let frame = chunk(b"VP8L", &[0x2F, 0, 0, 0, 0x10, 0b10_1101]);
        for _ in 0..20 {
            body.extend(chunk(b"ANMF", &[&[0; 16][..], &frame].concat()));
        }
        let size = (body.len() as u32 + 4).to_le_bytes();
        let webp = [&b"RIFF"[..], &size, b"WEBP", &body].concat();
        let frames: Vec<_> = webp_frames(&webp, &generous)
            .expect("the canvas fits")
            .map(|frame| frame.err())
            .collect();
        assert_eq!(frames.len(), 16);
        let twice = Some(WebpError::Lossless("a transform used twice"));
        assert!(frames[..15].iter().all(|e| *e == twice), "{frames:?}");
        assert_eq!(frames[15], Some(WebpError::TooManySamples { samples, max }));
        assert_eq!(webp_frame_count(&webp), 20);
    }

    /// The transfer function is the standard's, held to its own `powf` of the
    /// same number, and every byte comes back from its light.
    #[test]
    fn the_light_of_a_byte_is_srgbs() {
        let light = Light::new();
        for byte in 0..=255u8 {
            let value = f64::from(byte) / 255.0;
            let expect = match value <= 0.040_45 {
                true => value / 12.92,
                false => ((value + 0.055) / 1.055).powf(2.4),
            };
            assert!((light.of(byte) - expect).abs() < 1e-14, "{byte}");
            assert_eq!(light.byte(light.of(byte)), byte);
        }
        assert_eq!((light.byte(0.0), light.byte(1.0)), (0, 255));
        // Half the light of white is 188 and not 128.
        assert_eq!(light.byte(0.5), 188);
    }

    /// A frame's rectangle is what is on the canvas of it, a filled one has the
    /// colour, and one that is taken back has what was there.
    #[test]
    fn a_disposal_touches_the_rectangle_and_nothing_else() {
        let row = |canvas: &Canvas| {
            let pixels = canvas.pixels.chunks_exact(4);
            pixels.map(|pixel| pixel[0]).collect::<Vec<_>>()
        };
        let mut canvas = Canvas::new(3, 2, [9, 9, 9, 255]);
        let rect = canvas.rect((1, 1), (7, 7));
        canvas.restore_after(rect);
        canvas.fill(rect, [5; 4]);
        assert_eq!(row(&canvas), [9, 9, 9, 9, 5, 5]);
        canvas.dispose();
        assert_eq!(row(&canvas), [9; 6]);
        canvas.fill_after(rect, [1; 4]);
        canvas.dispose();
        assert_eq!(row(&canvas), [9, 9, 9, 9, 1, 1]);
        canvas.dispose();
        assert_eq!(row(&canvas), [9, 9, 9, 9, 1, 1], "once");
        // One that is off the canvas altogether, and one of no width.
        for rect in [canvas.rect((3, 0), (1, 1)), canvas.rect((1, 0), (0, 2))] {
            canvas.restore_after(rect);
            canvas.fill(rect, [7; 4]);
            canvas.dispose();
            assert_eq!(row(&canvas), [9, 9, 9, 9, 1, 1]);
        }
        assert!(canvas.pixel(3, 0).is_none() && canvas.pixel(0, 2).is_none());
    }

    /// A canvas that a frame came short on is not whole until what it lacks is
    /// covered, filled over or taken back.
    #[test]
    fn a_short_frame_is_felt_until_it_is_gone() {
        let mut canvas = Canvas::new(2, 1, [0; 4]);
        let (all, half) = (canvas.rect((0, 0), (2, 1)), canvas.rect((0, 0), (1, 1)));
        // A frame in the order that both formats have it: what the one before
        // left to be done, what this one leaves, and the frame.
        let mut next = |rect, after: u8, whole, covering| {
            canvas.dispose();
            match after {
                2 => canvas.fill_after(rect, [0; 4]),
                3 => canvas.restore_after(rect),
                _ => {}
            }
            canvas.drawn(rect, whole, covering);
            canvas.whole()
        };
        assert!(!next(all, 0, false, false));
        assert!(!next(half, 0, true, true), "half of it is covered");
        assert!(!next(all, 0, true, false), "with what shows through");
        assert!(next(all, 0, true, true));
        for after in [2, 3] {
            assert!(!next(half, after, false, false));
            assert!(next(half, 0, true, false), "{after}: it is gone");
        }
        // One that stays, and one over a part of it that does not.
        assert!(!next(all, 0, false, false));
        assert!(!next(half, 2, true, true));
        assert!(
            !next(all, 2, true, false),
            "the rest of what stayed is short"
        );
        assert!(next(half, 0, true, false), "all of it was filled over");
    }
}
