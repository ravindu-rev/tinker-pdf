//! A page rendered to one bit a pixel (RC-06.3, RC-06.4, RC-08.9;
//! `docs/design/output-pixel-models.md`, "1-bit monochrome", and
//! `docs/design/device-dependent-state.md`, "Halftones and their origin").
//!
//! The page is rendered as its colour render, opaque, and handed back as that
//! render's grey — each pixel as a `Gray8` buffer stores it, the grey transfer
//! function then applied (10.5) — and the grey is screened: by ordered dither
//! through the default screen anchored at the page frame, by Floyd–Steinberg
//! error diffusion from the page's first row, or by the document's halftones,
//! each point by the halftone of its topmost fully opaque object (11.7.5.2),
//! screened where the render keeps that plane
//! (`tinker_pdf_raster::halftone`). Each pixel's bit is the page's there
//! whatever region is asked (ruling 5): a screened pixel reads the threshold
//! at its device pixel, and a diffused region is diffused from the page's
//! first row across its full width down to the region's last row, and its
//! window kept.

use tinker_pdf_raster::halftone::{self, Cell, Diffusion};

use crate::resources::Operation;
use crate::{
    Bitmap, DisplayList, Drawn, Page, Parallelism, PixelFormat, PixelRegion, RenderOptions,
    RenderWarning, Stats,
};

/// A page rendered to one bit a pixel ([`Page::render_bilevel`]).
///
/// A page for a printer that has black and nothing else:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{Bilevel, Screening};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.5 g 0 0 100 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions::default();
/// let page: Bilevel = page.render_bilevel(&options, Screening::OrderedDither);
/// assert_eq!((page.width, page.stride), (200, 25));
/// // Half of the page is grey, of which half of the pixels are black.
/// let black: u32 = page.data.iter().map(|byte| byte.count_ones()).sum();
/// assert!((4500..5500).contains(&black));
/// assert!(page.to_png().is_some_and(|file| file.starts_with(b"\x89PNG")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A grey by the even pattern of a screen and by one that no eye makes a pattern of, each of
/// which has as much black:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::Screening;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.75 g 0 0 200 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let black = |screening: Screening| -> u32 {
///     let page = page.render_bilevel(&RenderOptions::default(), screening);
///     page.data.iter().map(|byte| byte.count_ones()).sum()
/// };
/// let (even, spread) = (black(Screening::OrderedDither), black(Screening::ErrorDiffusion));
/// assert!(even.abs_diff(spread) < 200 && (4800..5200).contains(&even));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
    /// By the document's halftones (10.6): each pixel compared with the
    /// threshold, at its device pixel, of the halftone in force when the
    /// topmost fully opaque object there was painted (11.7.5.2) — a type 6,
    /// 10 or 16 threshold array, or a type 5's `/Gray` entry or its
    /// `/Default` — its first threshold at `/HTO`'s point or the page
    /// frame's origin, under that halftone's `/TransferFunction` in place of
    /// the grey transfer function where it has one. Where no object set a
    /// halftone, the topmost is not fully opaque, nothing is painted, or a
    /// halftone cannot be screened with (`RenderWarning::UnsupportedHalftone`),
    /// the default screen, as [`Screening::OrderedDither`] screens.
    Halftones,
}

/// What a render hands a 1-bit render back: its composite's grey, or that
/// grey screened by the document's halftones, as `Gray8` of 0 where the
/// screen paints black and 255 where it paints white.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handing {
    /// The grey.
    Grey,
    /// The grey screened by the document's halftones.
    Screened,
}

impl Handing {
    /// `op`, its render handing back what this says.
    pub(crate) fn on(self, op: Operation) -> Operation {
        match self {
            Handing::Grey => op.greyed(),
            Handing::Screened => op.screened(),
        }
    }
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
    /// ordered dither and the document's halftones read the threshold at
    /// each device pixel, and error diffusion diffuses the page from its
    /// first row across its full width down to the region's last row and
    /// keeps the region's window, so a region at the foot of the page costs
    /// the page above it.
    ///
    /// A page for a fax, by the screens that the document itself asks for:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, Screening};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let fax = page.render_bilevel(&RenderOptions::at_dpi(204.0), Screening::Halftones);
    /// assert_eq!(fax.width, 567);
    /// assert_eq!((fax.data[0], fax.data[fax.stride - 2]), (0xFF, 0), "black at its left alone");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn render_bilevel(&self, options: &RenderOptions, screening: Screening) -> Bilevel {
        let base = colour_render(options);
        screened(
            options,
            screening,
            self.pixel_size(&base),
            |asked, handing| self.render_grey(asked, handing),
        )
    }

    /// The page's composite grey at `options` ([`Bilevel`]'s grey), or that
    /// grey screened by the document's halftones, as `handing` asks: drawn on
    /// the caller, handed back as `Gray8`.
    pub(crate) fn render_grey(&self, options: &RenderOptions, handing: Handing) -> Bitmap {
        let op = handing.on(self.render_operation(options, options.usage));
        self.render_reaching_in(options, op).0
    }
}

impl DisplayList {
    /// [`Page::render_bilevel`] from the recording: the same bits, its grey
    /// drawn as [`DisplayList::render`] draws a page.
    ///
    /// Both of the resolutions that a fax may have, from one recording:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, Screening};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let widths = [204.0, 408.0].map(|dpi| {
    ///     list.render_bilevel(&RenderOptions::at_dpi(dpi), Screening::ErrorDiffusion).width
    /// });
    /// assert_eq!(widths, [567, 1134]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn render_bilevel(&self, options: &RenderOptions, screening: Screening) -> Bilevel {
        let base = colour_render(options);
        screened(
            options,
            screening,
            self.page().pixel_size(&base),
            |asked, handing| self.render_handing(asked, Some(handing)),
        )
    }
}

/// The render a bilevel page's grey is drawn as: `options` opaque in `Rgb8`,
/// on the caller, through no destination — a 1-bit render screens its grey
/// and does not read one — and with its text in grey, since a 1-bit device
/// has no stripes to draw it in.
fn colour_render(options: &RenderOptions) -> RenderOptions {
    RenderOptions {
        format: PixelFormat::Rgb8,
        allow_cmyk: false,
        transparent: false,
        premultiplied: false,
        parallelism: Parallelism::Serial,
        destination: None,
        subpixel: None,
        ..options.clone()
    }
}

/// The bilevel page `options` and `screening` ask of a page `page` pixels
/// in size, its grey drawn by `grey` at the options it is handed, handed
/// back as the [`Handing`] it is handed.
fn screened(
    options: &RenderOptions,
    screening: Screening,
    page: (u32, u32),
    grey: impl FnOnce(&RenderOptions, Handing) -> Bitmap,
) -> Bilevel {
    let base = colour_render(options);
    match screening {
        Screening::Halftones => {
            let drawn = grey(&base, Handing::Screened);
            Bilevel {
                width: drawn.width,
                height: drawn.height,
                stride: halftone::row_bytes(drawn.width),
                data: packed(&drawn),
                warnings: drawn.warnings,
                stats: drawn.stats,
            }
        }
        Screening::OrderedDither => {
            let drawn = grey(&base, Handing::Grey);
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
        // Diffusion carries each pixel's error on to its neighbours, so a
        // pixel outside the rectangles a render is culled to would carry the
        // culled page's error into them: the page is drawn whole.
        Screening::ErrorDiffusion => {
            let whole = RenderOptions {
                cull_to: None,
                ..base
            };
            diffused(options, &whole, page, grey)
        }
    }
}

/// A device coordinate of a region, as the canvas places it.
fn clamped(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// `bitmap`'s `Gray8` rows, a byte a pixel and nothing between them.
fn plane(bitmap: &Bitmap) -> Vec<u8> {
    rows(&bitmap.data, bitmap.width, bitmap.height, bitmap.stride)
}

/// `height` rows of `width` bytes from `data`, `stride` bytes a row, with
/// nothing between them; a row `data` is short of reads as white.
fn rows(data: &[u8], width: u32, height: u32, stride: usize) -> Vec<u8> {
    let width = width as usize;
    let mut out = Vec::with_capacity(width.saturating_mul(height as usize));
    for y in 0..height as usize {
        let at = y * stride;
        match data.get(at..at + width) {
            Some(row) => out.extend_from_slice(row),
            None => out.resize(out.len() + width, 255),
        }
    }
    out
}

/// `bitmap`'s `Gray8` rows screened already ([`Handing::Screened`]),
/// packed: a pixel black where its byte is 0.
fn packed(bitmap: &Bitmap) -> Vec<u8> {
    let stride = halftone::row_bytes(bitmap.width);
    let mut bits = vec![0u8; stride.saturating_mul(bitmap.height as usize)];
    for y in 0..bitmap.height as usize {
        for x in 0..bitmap.width as usize {
            if bitmap.data.get(y * bitmap.stride + x) == Some(&0) {
                if let Some(byte) = bits.get_mut(y * stride + x / 8) {
                    *byte |= 0x80 >> (x % 8);
                }
            }
        }
    }
    bits
}

/// A render's grey: `Gray8` rows of `width` by `height` pixels, `stride`
/// bytes a row, the canvas standing at device pixel `at` of the page.
pub(crate) struct Grey<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: usize,
    pub(crate) at: (i32, i32),
}

/// **A render's grey screened by the document's halftones**
/// ([`Screening::Halftones`]; `docs/design/device-dependent-state.md`,
/// "Halftones and their origin"): each pixel against the cell of the
/// halftone `parameters` keep at its point (11.7.5.2), built once a render
/// for each halftone and origin by `source` at the render's `resolution`,
/// device pixels an inch, and against the default screen where they keep
/// none or the halftone is refused, each refusal named once in `warnings`
/// (`RenderWarning::UnsupportedHalftone`). Handed back in the grey's own
/// layout, 0 where the screen paints black and 255 where it paints white.
pub(crate) fn screen_by_halftones<S: Drawn>(
    source: &S,
    grey: Grey<'_>,
    parameters: Option<&tinker_pdf_render::DeviceParameters>,
    resolution: f64,
    warnings: &mut Vec<RenderWarning>,
) -> Vec<u8> {
    let Grey {
        data,
        width,
        height,
        stride,
        at,
    } = grey;
    let mut cells = vec![Cell::default_screen()];
    let choice = match parameters {
        None => Vec::new(),
        Some(parameters) => {
            let halftones = parameters.halftones();
            // Each entry's cell among `cells`, 0 the default screen; an entry
            // placing a halftone an earlier one placed takes its cell.
            let mut chosen: Vec<u8> = Vec::with_capacity(halftones.len());
            for (entry, placed) in halftones.iter().enumerate() {
                let Some(placed) = placed else {
                    chosen.push(0);
                    continue;
                };
                let earlier = halftones.iter().take(entry).position(|known| {
                    known.is_some_and(|known| {
                        known.origin == placed.origin && known.halftone == placed.halftone
                    })
                });
                let cell = match earlier.and_then(|at| chosen.get(at).copied()) {
                    Some(cell) => cell,
                    None => match source.halftone_cell(&placed.halftone, placed.origin, resolution)
                    {
                        Ok(cell) if cells.len() <= usize::from(u8::MAX) => {
                            cells.push(cell);
                            u8::try_from(cells.len() - 1).unwrap_or(0)
                        }
                        Ok(_) => 0,
                        Err((kind, reason)) => {
                            let refused = RenderWarning::UnsupportedHalftone {
                                kind,
                                reason: reason.to_string(),
                            };
                            if !warnings.contains(&refused) {
                                warnings.push(refused);
                            }
                            0
                        }
                    },
                };
                chosen.push(cell);
            }
            parameters
                .entries(at, width, height)
                .into_iter()
                .map(|entry| chosen.get(usize::from(entry)).copied().unwrap_or(0))
                .collect()
        }
    };
    let bits = halftone::screen_each(
        &rows(data, width, height, stride),
        width,
        height,
        at,
        &cells,
        &choice,
    );
    let row = halftone::row_bytes(width);
    let mut screened = vec![255u8; data.len()];
    for y in 0..height as usize {
        for x in 0..width as usize {
            let black = bits
                .get(y * row + x / 8)
                .is_some_and(|byte| byte & (0x80 >> (x % 8)) != 0);
            if black {
                if let Some(pixel) = screened.get_mut(y * stride + x) {
                    *pixel = 0;
                }
            }
        }
    }
    screened
}

/// Error diffusion of `options`' region of a page `page` pixels in size —
/// or the whole page with none — diffused from the page's first row across
/// its full width down to the region's last row, the region's window kept.
fn diffused(
    options: &RenderOptions,
    base: &RenderOptions,
    page: (u32, u32),
    grey: impl FnOnce(&RenderOptions, Handing) -> Bitmap,
) -> Bilevel {
    let Some(asked) = options.region else {
        let drawn = grey(base, Handing::Grey);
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
    let drawn = grey(&above, Handing::Grey);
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
