//! Coverage accumulated across draws, so abutting images do not conflate.
//!
//! # The artefact this exists to remove
//!
//! Two images that share an edge each cover the pixels along it *partly*.
//! Compositing them one after the other over the page leaves the page showing
//! through in between: a half-and-half boundary keeps a quarter of the
//! backdrop, because source-over of two half-covered draws is not the average
//! of them. That is conflation, and it is what every scanned document
//! assembled from strips is made of — a PCLM page is hundreds of them.
//!
//! The fix is not a better edge. It is to stop compositing between the two:
//! a run of image draws accumulates here first, coverage *adding* rather than
//! compositing, and reaches the canvas once. Two strips each covering half a
//! boundary pixel accumulate to one whole pixel of their average, which is
//! exactly what a render at twice the scale box-filters down to — the
//! metamorphic relation that measures this.
//!
//! # Why premultiplied, and why that fits in a byte
//!
//! Colour is stored already multiplied by its coverage, which is what makes
//! accumulation an addition rather than a weighted mean needing a divide per
//! draw. It cannot overflow a byte: coverage totals are held to 255, so the
//! sum of `colour x coverage / 255` over a pixel's fragments is at most 255 as
//! well. Four bytes a pixel, integers throughout, no float on the path —
//! ruling 4. A run of images of tints, for a plates canvas, holds a byte for
//! each tint and one of coverage a pixel by the same argument
//! ([`Fragments::with_channels`]).
//!
//! **At sixteen bits** (`docs/design/sixteen-bit.md`, "Images and image
//! runs") a run of light keeps a second plane beside its bytes
//! ([`Fragments::wide`]): premultiplied colour and coverage totals of two
//! bytes each, added as the bytes are. The bound carries over in form:
//! coverage totals are held to 65 535, so the sum of
//! `colour × coverage / 65 535` over a pixel's fragments is at most 65 535 as
//! well, and the two planes never overflow their width. The run reaches a
//! 16-bit canvas once, each pixel's colour and level at sixteen bits held to
//! the ones its bytes give.
//!
//! # What it deliberately does not do
//!
//! Fragments are *added*, so this is only correct for draws that do not
//! overlap. Two images stacked on each other are not fragments of one picture
//! and adding them would show both; [`Fragments::would_overlap`] is what the
//! caller asks before accumulating, and a true overlap ends the run instead.

use crate::blend::BlendMode;

/// `a·b / 65 535`, rounded to nearest.
fn mul16(a: u32, b: u32) -> u32 {
    ((u64::from(a) * u64::from(b) + 32_767) / 65_535) as u32
}
use crate::canvas::{mul255, Canvas, Color, Opacity};
use crate::fill::Mask;

/// A run of image draws, accumulated before any of it reaches the canvas.
#[derive(Clone, Debug)]
pub struct Fragments {
    /// Left edge in device pixels.
    x0: i32,
    /// Top edge in device pixels.
    y0: i32,
    /// Width in pixels.
    width: u32,
    /// Height in pixels.
    height: u32,
    /// The colour channels a pixel holds before its coverage: three, red,
    /// green and blue, for a run of light, and a tint a channel for a run of
    /// plate images.
    channels: usize,
    /// Premultiplied colour then coverage, `channels + 1` bytes a pixel,
    /// row-major.
    data: Vec<u8>,
    /// The same totals at sixteen bits, four a pixel, for a run of light
    /// opened by [`Fragments::wide`]; `None` otherwise.
    wide: Option<Vec<u16>>,
}

impl Fragments {
    /// An empty run of light over a device rectangle: premultiplied RGBA, four
    /// bytes a pixel.
    #[must_use]
    pub fn new(x0: i32, y0: i32, width: u32, height: u32) -> Fragments {
        Fragments::with_channels(x0, y0, width, height, 3)
    }

    /// An empty run over a device rectangle holding `channels` colour
    /// channels a pixel beside its coverage: for any count but three, a run
    /// of plate images ([`crate::image::accumulate_plate_image`]), a tint a
    /// colour channel of the plates canvas it reaches.
    #[must_use]
    pub fn with_channels(x0: i32, y0: i32, width: u32, height: u32, channels: usize) -> Fragments {
        let len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(channels.saturating_add(1));
        Fragments {
            x0,
            y0,
            width,
            height,
            channels,
            data: vec![0; len],
            wide: None,
        }
    }

    /// An empty run of light over a device rectangle at both depths: its
    /// bytes as [`Fragments::new`]'s, and beside them the same totals at
    /// sixteen bits, which a draw into it adds and a 16-bit canvas
    /// composites (`docs/design/sixteen-bit.md`, "Images and image runs").
    #[must_use]
    pub fn wide(x0: i32, y0: i32, width: u32, height: u32) -> Fragments {
        let mut run = Fragments::new(x0, y0, width, height);
        run.wide = Some(vec![0; run.data.len()]);
        run
    }

    /// Whether the run keeps its totals at sixteen bits too.
    #[must_use]
    pub fn is_wide(&self) -> bool {
        self.wide.is_some()
    }

    /// The colour channels a pixel holds beside its coverage.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// How many pixels the run is holding, which is what a budget counts.
    #[must_use]
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The device rectangle, as `(x0, y0, width, height)`.
    #[must_use]
    pub fn region(&self) -> (i32, i32, u32, u32) {
        (self.x0, self.y0, self.width, self.height)
    }

    /// Whether anything has been accumulated at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|byte| *byte == 0)
    }

    /// Takes back everything accumulated over the device rectangle
    /// `(x0, y0, width, height)`, at both depths, so the run composites
    /// nothing there: the draws a render culled to rectangles joined the run
    /// with, for its decisions, and does not paint
    /// (`docs/design/render-controls.md`, "Culling to rectangles").
    pub fn clear(&mut self, (x0, y0, width, height): (i32, i32, u32, u32)) {
        let per = self.channels.saturating_add(1);
        let right = x0.saturating_add(i32::try_from(width).unwrap_or(i32::MAX));
        let bottom = y0.saturating_add(i32::try_from(height).unwrap_or(i32::MAX));
        let (left, top) = (x0.max(self.x0), y0.max(self.y0));
        let right = right.min(
            self.x0
                .saturating_add(i32::try_from(self.width).unwrap_or(i32::MAX)),
        );
        let bottom = bottom.min(
            self.y0
                .saturating_add(i32::try_from(self.height).unwrap_or(i32::MAX)),
        );
        for y in top..bottom {
            let (Some(start), Some(end)) = (self.at(left, y), self.at(right - 1, y)) else {
                continue;
            };
            let end = end.saturating_add(per);
            if let Some(row) = self.data.get_mut(start..end) {
                row.fill(0);
            }
            if let Some(row) = self.wide.as_mut().and_then(|wide| wide.get_mut(start..end)) {
                row.fill(0);
            }
        }
    }

    /// The index of a device pixel, or `None` outside the run.
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let col = i64::from(x) - i64::from(self.x0);
        let row = i64::from(y) - i64::from(self.y0);
        if col < 0 || row < 0 || col >= i64::from(self.width) || row >= i64::from(self.height) {
            return None;
        }
        usize::try_from(row * i64::from(self.width) + col)
            .ok()?
            .checked_mul(self.channels.checked_add(1)?)
    }

    /// Whether a draw covering `shape` would land on coverage already here.
    ///
    /// Abutment is not overlap, and the difference is a rounding term: two
    /// strips meeting exactly contribute 128 and 128, which is 256 rather than
    /// 255 because each was rounded up independently. [`SLACK`] is what
    /// separates that from an image genuinely drawn over another, which must
    /// end the run — adding it would show both pictures at once.
    ///
    /// The walk is the shape's own rectangle, in device pixels wherever they
    /// are; a shape that reads a value other than zero outside itself covers
    /// the run's whole rectangle too, and the walk is that one.
    #[must_use]
    pub fn would_overlap(&self, shape: &Mask) -> bool {
        /// Coverage levels of overshoot that are rounding rather than overlap.
        const SLACK: u32 = 24;

        let (x0, y0, width, height) = if shape.outside == 0 {
            (shape.x0, shape.y0, shape.width, shape.height)
        } else {
            (self.x0, self.y0, self.width, self.height)
        };
        let x1 = x0.saturating_add(i32::try_from(width).unwrap_or(i32::MAX));
        let y1 = y0.saturating_add(i32::try_from(height).unwrap_or(i32::MAX));
        for y in y0..y1 {
            for x in x0..x1 {
                let covered = u32::from(shape.at(x, y));
                if covered == 0 {
                    continue;
                }
                let Some(index) = self.at(x, y) else {
                    continue;
                };
                let held = u32::from(self.data.get(index + self.channels).copied().unwrap_or(0));
                if held + covered > 255 + SLACK {
                    return true;
                }
            }
        }
        false
    }

    /// Adds one fragment at device pixel `(x, y)`: `color` covering
    /// `coverage` of the pixel.
    pub fn add(&mut self, x: i32, y: i32, color: Color, coverage: u8) {
        if self.channels != 3 {
            return;
        }
        let Some(index) = self.at(x, y) else {
            return;
        };
        let Some(slot) = self.data.get_mut(index..index + 4) else {
            return;
        };
        // Held to 255 in total, which is what keeps the premultiplied sums
        // inside a byte as well. An overlap large enough to matter was refused
        // by `would_overlap` before the run got here; what is clamped away is
        // the rounding term of an exact abutment.
        let room = 255 - u32::from(slot[3]);
        let taken = u32::from(coverage).min(room);
        if taken == 0 {
            return;
        }
        for (channel, value) in [color.r, color.g, color.b].into_iter().enumerate() {
            let added = mul255(taken, u32::from(value));
            slot[channel] = (u32::from(slot[channel]) + added).min(255) as u8;
        }
        slot[3] = (u32::from(slot[3]) + taken).min(255) as u8;
    }

    /// Adds one fragment at both depths: [`Fragments::add`]'s on the bytes,
    /// and on a run opened by [`Fragments::wide`] the same addition at
    /// sixteen bits — `light` the colour, each channel's top byte `color`'s,
    /// and the fragment's coverage the product of its edge's and its
    /// sample's, `(covered, own)`, held to `coverage`.
    pub fn add_wide(
        &mut self,
        x: i32,
        y: i32,
        color: Color,
        light: [u32; 3],
        coverage: u8,
        (covered, own): (u32, u32),
    ) {
        self.add(x, y, color, coverage);
        let Some(index) = self.at(x, y) else {
            return;
        };
        let Some(slot) = self
            .wide
            .as_mut()
            .and_then(|wide| wide.get_mut(index..index + 4))
        else {
            return;
        };
        let low = 256 * u32::from(coverage);
        let coverage16 = mul16(covered, own).clamp(low, low + 255);
        let room = 65_535 - u32::from(slot[3]);
        let taken = coverage16.min(room);
        if taken == 0 {
            return;
        }
        for (channel, value) in light.into_iter().enumerate() {
            let added = mul16(taken, value.min(65_535));
            slot[channel] = (u32::from(slot[channel]) + added).min(65_535) as u16;
        }
        slot[3] = (u32::from(slot[3]) + taken).min(65_535) as u16;
    }

    /// Adds one fragment of tints at device pixel `(x, y)` to a run of plate
    /// images: `tints` covering `coverage` of the pixel, each premultiplied
    /// and added as [`Fragments::add`] adds a colour, a channel past `tints`
    /// adding no ink. A run of light takes none.
    pub fn add_tints(&mut self, x: i32, y: i32, tints: &[u8], coverage: u8) {
        let channels = self.channels;
        if channels == 3 {
            return;
        }
        let Some(index) = self.at(x, y) else {
            return;
        };
        let Some(slot) = self.data.get_mut(index..index + channels + 1) else {
            return;
        };
        let room = 255 - u32::from(slot[channels]);
        let taken = u32::from(coverage).min(room);
        if taken == 0 {
            return;
        }
        for (held, tint) in slot.iter_mut().zip(tints).take(channels) {
            let added = mul255(taken, u32::from(*tint));
            *held = (u32::from(*held) + added).min(255) as u8;
        }
        slot[channels] = (u32::from(slot[channels]) + taken).min(255) as u8;
    }

    /// Composites the whole run onto the canvas, once.
    ///
    /// `alpha`, `blend` and `clip` are the graphics state the run was opened
    /// with; they apply to the accumulated picture rather than to each draw,
    /// which is the point — a run is one element for compositing purposes.
    pub fn composite(
        &self,
        canvas: &mut Canvas,
        alpha: f64,
        blend: BlendMode,
        clip: Option<&Mask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        let whole = (
            self.x0,
            self.y0,
            self.x0.saturating_add(self.width as i32),
            self.y0.saturating_add(self.height as i32),
        );
        self.composite_region(canvas, whole, alpha, blend, clip, stop);
    }

    /// Composites only the part of the run inside `region`.
    ///
    /// A run is allocated across the canvas but rarely covers it, and a page
    /// of small stamps would otherwise pay for the paper at every flush. The
    /// caller passes the rectangle it actually painted, as `(x0, y0, x1, y1)`
    /// with the far edges exclusive, in device pixels — the frame the run and
    /// the clip are in, which the canvas's own origin places it in.
    pub fn composite_region(
        &self,
        canvas: &mut Canvas,
        region: (i32, i32, i32, i32),
        alpha: f64,
        blend: BlendMode,
        clip: Option<&Mask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        self.composite_region_inked(canvas, region, alpha, blend, clip, None, stop);
    }

    /// As [`Fragments::composite_region`], for a run every draw of which
    /// painted one ink: a stencil's fill colour's own components, which a
    /// [`crate::PixelFormat::CmykA8`] canvas composites in place of the run's
    /// light turned back into ink ([`Canvas::blend_pixel_inked`]). The caller
    /// keeps a run to one ink; every other format never reads it.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_region_inked(
        &self,
        canvas: &mut Canvas,
        region: (i32, i32, i32, i32),
        alpha: f64,
        blend: BlendMode,
        clip: Option<&Mask>,
        ink: Option<[u8; 4]>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        if self.channels != 3 {
            self.composite_region_plates(canvas, region, alpha, blend, clip, stop);
            return;
        }
        // The run's alpha, read once: each pixel's level is it times the run's
        // coverage and the clip, made a level without a call to `round`.
        let opacity = Opacity::new(alpha);
        let (rx0, ry0, rx1, ry1) = region;
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        let (cx, cy, cw, ch) = canvas.device_rect();
        let clamp = |value: i32, lo: i32, extent: u32| {
            value.clamp(
                lo,
                lo.saturating_add(i32::try_from(extent).unwrap_or(i32::MAX)),
            )
        };
        let x0 = clamp(rx0.max(self.x0), cx, cw);
        let y0 = clamp(ry0.max(self.y0), cy, ch);
        let x1 = clamp(rx1.min(self.x0.saturating_add(self.width as i32)), cx, cw);
        let y1 = clamp(ry1.min(self.y0.saturating_add(self.height as i32)), cy, ch);

        for py in y0..y1 {
            if stop.is_some_and(|stop| stop()) {
                return;
            }
            for px in x0..x1 {
                let Some(index) = self.at(px, py) else {
                    continue;
                };
                let Some(slot) = self.data.get(index..index + 4) else {
                    continue;
                };
                let covered = u32::from(slot[3]);
                if covered == 0 {
                    continue;
                }
                let clipped = clip.map_or(255, |mask| mask.at(px, py));
                if clipped == 0 {
                    continue;
                }
                // Back out of premultiplication: the stored channel is the
                // colour already scaled by its own coverage, and the canvas
                // wants the colour and the coverage apart.
                let straight =
                    |channel: u32| ((channel * 255 + covered / 2) / covered).min(255) as u8;
                let color = Color::rgb(
                    straight(u32::from(slot[0])),
                    straight(u32::from(slot[1])),
                    straight(u32::from(slot[2])),
                );
                let level = opacity.level_two(slot[3], clipped);
                let Some((x, y)) = canvas.local(px, py) else {
                    continue;
                };
                // At sixteen bits, from the totals kept at that width, each
                // held to what the bytes give.
                let wide = self
                    .wide
                    .as_ref()
                    .filter(|_| canvas.format.is_wide())
                    .and_then(|wide| wide.get(index..index + 4));
                match wide {
                    Some(totals) if totals[3] != 0 => {
                        let covered16 = u64::from(totals[3]);
                        let straight16 = |channel: u16, byte: u8| {
                            let value = ((u64::from(channel) * 65_535 + covered16 / 2) / covered16)
                                .min(65_535) as u32;
                            value.clamp(256 * u32::from(byte), 256 * u32::from(byte) + 255)
                        };
                        let light = [
                            straight16(totals[0], color.r),
                            straight16(totals[1], color.g),
                            straight16(totals[2], color.b),
                        ];
                        let level16 = opacity.level_two16(
                            u32::from(totals[3]),
                            257 * u32::from(clipped),
                            level,
                        );
                        canvas.blend_pixel_light16(
                            x,
                            y,
                            color,
                            Some(light),
                            ink,
                            (level, level16),
                            blend,
                        );
                    }
                    _ => canvas.blend_pixel_level(x, y, color, ink, level, blend),
                }
            }
        }
    }

    /// [`Fragments::composite_region`] for a run of plate images: each
    /// pixel's tints backed out of premultiplication and composited onto the
    /// canvas at the run's coverage, the clip and `alpha`, every colour
    /// channel the tint of the same index and one past the run's taking no
    /// ink ([`Canvas::blend_tints_level`]), as a run of light composites its
    /// colour. [`Fragments::composite_region`] and its inked twin come here
    /// for such a run.
    pub fn composite_region_plates(
        &self,
        canvas: &mut Canvas,
        region: (i32, i32, i32, i32),
        alpha: f64,
        blend: BlendMode,
        clip: Option<&Mask>,
        stop: Option<&dyn Fn() -> bool>,
    ) {
        let opacity = Opacity::new(alpha);
        let (rx0, ry0, rx1, ry1) = region;
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        let (cx, cy, cw, ch) = canvas.device_rect();
        let clamp = |value: i32, lo: i32, extent: u32| {
            value.clamp(
                lo,
                lo.saturating_add(i32::try_from(extent).unwrap_or(i32::MAX)),
            )
        };
        let x0 = clamp(rx0.max(self.x0), cx, cw);
        let y0 = clamp(ry0.max(self.y0), cy, ch);
        let x1 = clamp(rx1.min(self.x0.saturating_add(self.width as i32)), cx, cw);
        let y1 = clamp(ry1.min(self.y0.saturating_add(self.height as i32)), cy, ch);
        let channels = self.channels;
        let mut tints = vec![0u8; channels];
        for py in y0..y1 {
            if stop.is_some_and(|stop| stop()) {
                return;
            }
            for px in x0..x1 {
                let Some(index) = self.at(px, py) else {
                    continue;
                };
                let Some(slot) = self.data.get(index..index + channels + 1) else {
                    continue;
                };
                let covered = u32::from(slot[channels]);
                if covered == 0 {
                    continue;
                }
                let clipped = clip.map_or(255, |mask| mask.at(px, py));
                if clipped == 0 {
                    continue;
                }
                // Back out of premultiplication, as a run of light does.
                for (tint, held) in tints.iter_mut().zip(slot) {
                    *tint = ((u32::from(*held) * 255 + covered / 2) / covered).min(255) as u8;
                }
                let level = opacity.level_two(slot[channels], clipped);
                let Some((x, y)) = canvas.local(px, py) else {
                    continue;
                };
                canvas.blend_tints_level(x, y, &tints, 255, level, blend);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle cleared holds nothing at either depth, the pixels beside
    /// it keep what they held, and a rectangle reaching past the run clears
    /// only the run's own pixels.
    #[test]
    fn a_cleared_rectangle_holds_nothing_and_the_rest_is_kept() {
        let colour = Color {
            r: 10,
            g: 20,
            b: 30,
            a: 255,
        };
        let mut run = Fragments::wide(0, 0, 4, 2);
        for y in 0..2 {
            for x in 0..4 {
                run.add_wide(x, y, colour, [2570, 5140, 7710], 200, (65_535, 51_400));
            }
        }
        run.clear((1, 0, 2, 2));
        let pixel = |run: &Fragments, x, y| {
            let at = run.at(x, y).expect("inside the run");
            let wide = run.wide.as_ref().expect("a wide run");
            (run.data[at..at + 4].to_vec(), wide[at..at + 4].to_vec())
        };
        for (x, y) in [(1, 0), (2, 0), (1, 1), (2, 1)] {
            assert_eq!(pixel(&run, x, y), (vec![0; 4], vec![0; 4]), "({x}, {y})");
        }
        for (x, y) in [(0, 0), (3, 0), (0, 1), (3, 1)] {
            let (bytes, wide) = pixel(&run, x, y);
            assert_eq!(bytes[3], 200, "({x}, {y}) keeps its coverage");
            assert!(wide[3] > 0, "({x}, {y}) keeps it at sixteen bits");
        }
        run.clear((-5, -5, 20, 20));
        assert!(run.is_empty());
        assert!(run
            .wide
            .as_ref()
            .is_some_and(|wide| wide.iter().all(|v| *v == 0)));
    }
}
