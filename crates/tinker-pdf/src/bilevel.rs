//! A page rendered to one bit a pixel (RC-06.3, RC-06.4;
//! `docs/design/output-pixel-models.md`, "1-bit monochrome").
//!
//! The page is rendered as its colour render, opaque, and handed back as that
//! render's grey — each pixel as a `Gray8` buffer stores it, the grey transfer
//! function then applied (10.5) — and the grey is screened: by ordered dither
//! through the default screen anchored at the page frame, or by
//! Floyd–Steinberg error diffusion from the page's first row
//! (`tinker_pdf_raster::halftone`). Each pixel's bit is the page's there
//! whatever region is asked (ruling 5): a dithered pixel reads the threshold
//! at its device pixel, and a diffused region is diffused from the page's
//! first row across its full width down to the region's last row, and its
//! window kept.

use tinker_pdf_raster::halftone::{self, Cell, Diffusion};

use crate::{
    Bitmap, DisplayList, Page, Parallelism, PixelFormat, PixelRegion, RenderOptions, RenderWarning,
    Stats,
};

/// A page rendered to one bit a pixel ([`Page::render_bilevel`]).
#[derive(Clone, Debug)]
pub struct Bilevel {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bytes per row: `width` bits rounded up to whole bytes.
    pub stride: usize,
    /// Rows from the top; in each, pixels from the left, the most
    /// significant bit first. A set bit is black, a clear one white, as a
    /// PBM file stores them; the bits past `width` in a row's last byte are
    /// clear.
    pub data: Vec<u8>,
    /// What the renderer could not do exactly (ruling 2).
    pub warnings: Vec<RenderWarning>,
    /// What the render counted, when `RenderOptions::stats` asked.
    pub stats: Option<Stats>,
}

/// How a 1-bit render decides each pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Screening {
    /// Ordered dither through the default screen: the 16 × 16
    /// dispersed-dot matrix, a pixel black where its grey is below the
    /// threshold at its device pixel, anchored at the page frame's origin.
    OrderedDither,
    /// Floyd–Steinberg error diffusion in raster order from the page's
    /// first row, in integers.
    ErrorDiffusion,
}

impl Bilevel {
    /// The bilevel page as a PNG file: greyscale of bit depth 1, a sample of
    /// 0 black (ISO/IEC 15948 Table 11.1), so each bit is written inverted.
    /// `None` for a bilevel that is no picture: no pixels, or rows shorter
    /// than its width.
    #[must_use]
    pub fn to_png(&self) -> Option<Vec<u8>> {
        let row = halftone::row_bytes(self.width);
        // A sample of 0 is black in PNG and a set bit black here; the bits
        // past the width stay clear.
        let mut inverted = Vec::with_capacity(row.saturating_mul(self.height as usize));
        for y in 0..self.height as usize {
            let source = self.data.get(y * self.stride..y * self.stride + row)?;
            for (index, byte) in source.iter().enumerate() {
                let kept = (self.width as usize - index * 8).min(8);
                let mask = if kept >= 8 { 0xFF } else { !(0xFFu8 >> kept) };
                inverted.push(!byte & mask);
            }
        }
        tinker_pdf_filters::png_encode_bilevel(self.width, self.height, row, &inverted).ok()
    }
}

impl Page {
    /// **The page rendered to one bit a pixel**, screened as `screening`
    /// says (`docs/design/output-pixel-models.md`, "1-bit monochrome").
    ///
    /// The same options as a render, through the same pipeline: the scale,
    /// the region, anti-aliasing, the content and annotation switches, the
    /// usage and layers, a soft proof, cancellation and stats apply; the
    /// format, `allow_cmyk`, `transparent` and `premultiplied` do not, since
    /// a bilevel page has one layout and no alpha, and it is drawn on the
    /// caller whatever `parallelism` asks. Each pixel is the grey of the
    /// page's opaque colour render there, as `Gray8` stores it, under the
    /// grey transfer function. A region's bits are the page's bits there:
    /// ordered dither reads the threshold at each device pixel, and error
    /// diffusion diffuses the page from its first row across its full width
    /// down to the region's last row and keeps the region's window, so a
    /// region at the foot of the page costs the page above it.
    #[must_use]
    pub fn render_bilevel(&self, options: &RenderOptions, screening: Screening) -> Bilevel {
        let base = colour_render(options);
        screened(options, screening, self.pixel_size(&base), |asked| {
            self.render_grey(asked)
        })
    }

    /// The page's composite grey at `options` ([`Bilevel`]'s grey): drawn on
    /// the caller, handed back as `Gray8`.
    pub(crate) fn render_grey(&self, options: &RenderOptions) -> Bitmap {
        let op = self.render_operation(options, options.usage).greyed();
        self.render_reaching_in(options, op).0
    }
}

impl DisplayList {
    /// [`Page::render_bilevel`] from the recording: the same bits, its grey
    /// drawn as [`DisplayList::render`] draws a page.
    #[must_use]
    pub fn render_bilevel(&self, options: &RenderOptions, screening: Screening) -> Bilevel {
        let base = colour_render(options);
        screened(options, screening, self.page().pixel_size(&base), |asked| {
            self.render_handing(asked, true)
        })
    }
}

/// The render a bilevel page's grey is drawn as: `options` opaque in `Rgb8`,
/// on the caller, and through no destination — a 1-bit render screens its
/// grey and does not read one.
fn colour_render(options: &RenderOptions) -> RenderOptions {
    RenderOptions {
        format: PixelFormat::Rgb8,
        allow_cmyk: false,
        transparent: false,
        premultiplied: false,
        parallelism: Parallelism::Serial,
        destination: None,
        ..options.clone()
    }
}

/// The bilevel page `options` and `screening` ask of a page `page` pixels
/// in size, its grey drawn by `grey` at the options it is handed.
fn screened(
    options: &RenderOptions,
    screening: Screening,
    page: (u32, u32),
    grey: impl FnOnce(&RenderOptions) -> Bitmap,
) -> Bilevel {
    let base = colour_render(options);
    match screening {
        Screening::OrderedDither => {
            let drawn = grey(&base);
            let at = options
                .region
                .map_or((0, 0), |region| (clamped(region.x), clamped(region.y)));
            let plane = plane(&drawn);
            let data = halftone::screen(
                &plane,
                drawn.width,
                drawn.height,
                at,
                &Cell::default_screen(),
            );
            Bilevel {
                width: drawn.width,
                height: drawn.height,
                stride: halftone::row_bytes(drawn.width),
                data,
                warnings: drawn.warnings,
                stats: drawn.stats,
            }
        }
        Screening::ErrorDiffusion => diffused(options, &base, page, grey),
    }
}

/// A device coordinate of a region, as the canvas places it.
fn clamped(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// `bitmap`'s `Gray8` rows, a byte a pixel and nothing between them.
fn plane(bitmap: &Bitmap) -> Vec<u8> {
    let width = bitmap.width as usize;
    let mut out = Vec::with_capacity(width.saturating_mul(bitmap.height as usize));
    for y in 0..bitmap.height as usize {
        let at = y * bitmap.stride;
        match bitmap.data.get(at..at + width) {
            Some(row) => out.extend_from_slice(row),
            None => out.resize(out.len() + width, 255),
        }
    }
    out
}

/// Error diffusion of `options`' region of a page `page` pixels in size —
/// or the whole page with none — diffused from the page's first row across
/// its full width down to the region's last row, the region's window kept.
fn diffused(
    options: &RenderOptions,
    base: &RenderOptions,
    page: (u32, u32),
    grey: impl FnOnce(&RenderOptions) -> Bitmap,
) -> Bilevel {
    let Some(asked) = options.region else {
        let drawn = grey(base);
        let data = Diffusion::new(drawn.width).rows(&plane(&drawn), drawn.height);
        return Bilevel {
            width: drawn.width,
            height: drawn.height,
            stride: halftone::row_bytes(drawn.width),
            data,
            warnings: drawn.warnings,
            stats: drawn.stats,
        };
    };
    // The window: the region trimmed to the page, as a render trims it.
    let (page_width, page_height) = page;
    let x0 = asked.x.min(page_width);
    let y0 = asked.y.min(page_height);
    let x1 = asked.x.saturating_add(asked.width).min(page_width);
    let y1 = asked.y.saturating_add(asked.height).min(page_height);
    let window = PixelRegion::new(x0, y0, x1 - x0, y1 - y0);
    // Every row from the page's first down to the window's last, across the
    // page's full width.
    let above = RenderOptions {
        region: Some(PixelRegion::new(0, 0, page_width, y1)),
        ..base.clone()
    };
    let drawn = grey(&above);
    let bits = Diffusion::new(drawn.width).rows(&plane(&drawn), drawn.height);
    let from = halftone::row_bytes(drawn.width);
    let stride = halftone::row_bytes(window.width);
    let mut data = vec![0u8; stride.saturating_mul(window.height as usize)];
    for row in 0..window.height as usize {
        let y = window.y as usize + row;
        for col in 0..window.width as usize {
            let x = window.x as usize + col;
            let black = bits
                .get(y * from + x / 8)
                .is_some_and(|byte| byte & (0x80 >> (x % 8)) != 0);
            if black {
                if let Some(byte) = data.get_mut(row * stride + col / 8) {
                    *byte |= 0x80 >> (col % 8);
                }
            }
        }
    }
    let mut warnings = drawn.warnings;
    // Ruling 10: a window smaller than the rectangle asked for is said.
    if window != asked {
        warnings.push(RenderWarning::RegionClamped {
            requested: asked,
            applied: window,
        });
    }
    Bilevel {
        width: window.width,
        height: window.height,
        stride,
        data,
        warnings,
        stats: drawn.stats,
    }
}
