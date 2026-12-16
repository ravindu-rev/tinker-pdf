//! Netpbm output (FO-01): a [`Bitmap`] written as PBM, PGM, PPM, PAM or the
//! portable inkmap ([`Bitmap::to_netpbm`]), and a 1-bit page as PBM
//! ([`Bilevel::to_pbm`]), each through `tinker_pdf_filters::netpbm_encode`,
//! the writer beside the family's reader (`docs/features/rendering.md`,
//! "Netpbm output").
//!
//! A bitmap's pixels reach each member as `Bitmap::converted` would re-express
//! them, a pixel at a time, and the halftone of PBM and the inkmap is
//! `tinker_pdf_raster::halftone`'s, the screens a 1-bit render uses: so every
//! row a picture is made of is made the same way whatever rows come before it
//! in a call, and [`NetpbmRows`] carries the one state that does read them,
//! the halftone's, from one call to the next.

use std::borrow::Cow;

use tinker_pdf_filters::{netpbm_encode, NetpbmColour, NetpbmSamples, NetpbmSource};
use tinker_pdf_raster::halftone::{self, Cell, Diffusion};
use tinker_pdf_raster::toolbox::{self, Layout};

use crate::{Bilevel, Bitmap, BitmapSpace, PixelFormat, Screening};

/// A member of the Netpbm family ([`Bitmap::to_netpbm`]): the raw form of
/// each, a byte a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NetpbmKind {
    /// PBM (`P4`), one bit a pixel, `1` black: the bitmap's grey, as `Pgm`
    /// writes it, halftoned by the screening. [`Bilevel::to_pbm`] writes a
    /// page [`crate::Page::render_bilevel`] has halftoned already.
    Pbm(Screening),
    /// PGM (`P5`): the bitmap's grey, `Color::luma` of its light.
    Pgm,
    /// PPM (`P6`): the bitmap's light, red, green and blue.
    Ppm,
    /// PAM (`P7`): the bitmap's own components — grey, RGB or ink, with the
    /// alpha where it has one — under the tuple type that names them.
    Pam,
    /// The portable inkmap: a PAM of one bit a component of CMYK, tuple type
    /// `CMYK` at a maxval of 1 — the bitmap's ink, each of its four planes
    /// halftoned by the screening.
    Pkm(Screening),
}

impl Bitmap {
    /// **This bitmap as a Netpbm file** of `kind`, a byte a sample, its header
    /// the format description's minimal subset — `P4`, `P5` and `P6` with the
    /// width, the height and a maxval of 255 on lines of their own — or a
    /// PAM's lines, `WIDTH`, `HEIGHT`, `DEPTH`, `MAXVAL` and `TUPLTYPE`
    /// (`docs/features/rendering.md`, "Netpbm output").
    ///
    /// Each pixel is re-expressed as [`Bitmap::converted`] would: straightened
    /// where the bitmap is premultiplied — the descriptions' alpha is an
    /// opacity over a foreground colour, never multiplied into it — read as a
    /// canvas of its format reads it, and written in the layout the member
    /// holds, its alpha dropped where the member has none:
    ///
    /// | `PixelFormat` | `Pgm` and `Pbm` | `Ppm` | `Pam` | `Pkm` |
    /// | --- | --- | --- | --- | --- |
    /// | `Gray8`, `GrayA8` | the grey | `(v, v, v)` | `GRAYSCALE`, `GRAYSCALE_ALPHA`: the bytes | ink by 8.6.4.4's maximum-undercolour-removal inverse |
    /// | `Rgb8`, `Rgba8` | `Color::luma` | the bytes | `RGB`, `RGB_ALPHA`: the bytes | likewise |
    /// | `Bgr8`, `Bgra8` | likewise | red first | `RGB`, `RGB_ALPHA`: red first | likewise |
    /// | `CmykA8` | the grey of the light 8.6.4.4 gives | that light | `CMYK_ALPHA`: the ink as it is | the ink as it is |
    /// | `LabA8` | the grey of its light | its light | `RGB_ALPHA`: its light, as `to_png` writes it | ink of its light |
    /// | sixteen bits | as the 8-bit format, of the top bytes | | | |
    /// | `Plates`, `Plates16` | `None` | `None` | `None` | `None` |
    ///
    /// A sixteen-bit bitmap is written as its top bytes, which are the 8-bit
    /// render's bytes, as [`Bitmap::to_png`] writes one: its file is the
    /// 8-bit render's file (`docs/design/sixteen-bit.md`).
    ///
    /// **The halftone** of `Pbm` and `Pkm` is a 1-bit render's
    /// ([`crate::Page::render_bilevel`]) taken over the bitmap as a page whose
    /// top-left pixel is the page frame's origin: `OrderedDither` the 16 × 16
    /// dispersed-dot screen, a pixel black where its grey is below the
    /// threshold at it; `ErrorDiffusion` Floyd–Steinberg in raster order from
    /// the first row, in integers; and `Halftones` the default screen, as
    /// `OrderedDither`, since a bitmap carries none of its document's
    /// halftones and 10.6 leaves the default screen where no object set one.
    /// An inkmap screens each of its four planes so, a plane's grey `255 −
    /// ink`, each set where its grey screens black.
    ///
    /// **A destination's device values** ([`BitmapSpace::Device`]) are
    /// written as they are by the members whose layout is the device's —
    /// `Pgm`, `Pbm` and `Pam` of a grey device, `Ppm` and `Pam` of an RGB one,
    /// `Pam` and `Pkm` of a CMYK one — and the others answer `None`: writing
    /// them as another model's would be a conversion through the profile this
    /// does not make, and a Netpbm file carries no profile.
    ///
    /// `None` also exactly where [`Bitmap::to_png`] answers it for a bitmap
    /// that is not a picture, and for a result whose bytes cannot be
    /// allocated. [`Bilevel::to_pbm`] writes a 1-bit page.
    #[must_use]
    pub fn to_netpbm(&self, kind: NetpbmKind) -> Option<Vec<u8>> {
        let layout = self.layout();
        let mut rows = NetpbmRows::new(kind, &layout, &self.space)?;
        let made = rows.next(&layout, &self.data)?;
        netpbm_encode(&NetpbmSource {
            width: self.width,
            height: self.height,
            samples: rows.samples(),
            stride: made.stride,
            data: &made.data,
        })
        .ok()
    }
}

impl Bilevel {
    /// **The 1-bit page as a PBM file** (`P4`): its header the description's
    /// minimal subset, `P4`, then the width and the height, and its rows the
    /// bits as the page holds them — a set bit black, which is PBM's `1` —
    /// the bits past the width in each row's last byte clear. `None` for a
    /// bilevel that is no picture: no pixels, a stride shorter than a row, or
    /// rows its data is short of.
    #[must_use]
    pub fn to_pbm(&self) -> Option<Vec<u8>> {
        netpbm_encode(&NetpbmSource {
            width: self.width,
            height: self.height,
            samples: NetpbmSamples::Pbm,
            stride: self.stride,
            data: &self.data,
        })
        .ok()
    }
}

/// The rows of a picture made into a member's samples: handed the picture's
/// rows from its first, in any number of calls, it makes each row as a call
/// handed every row at once would, carrying the halftone's state — an
/// ordered dither's phase and an error diffusion's carried error — from one
/// call to the next.
pub(crate) struct NetpbmRows {
    kind: NetpbmKind,
    /// The layout the pixels are re-expressed in before they are written.
    target: PixelFormat,
    /// What the leaf writes.
    samples: NetpbmSamples,
    width: u32,
    /// The picture row the next rows start at.
    row: u32,
    /// The default screen, for an ordered dither.
    cell: Option<Cell>,
    /// Floyd–Steinberg's state, a plane each, for an error diffusion.
    diffusion: Vec<Diffusion>,
}

/// A call's rows as the member holds them, `stride` bytes apart: the rows
/// handed over, borrowed, where they are already the member's samples.
pub(crate) struct Made<'a> {
    pub(crate) stride: usize,
    pub(crate) data: Cow<'a, [u8]>,
}

impl NetpbmRows {
    /// Rows of `kind` from a picture of `layout`'s format and width whose
    /// components are `space`'s; `None` where the member cannot hold it — a
    /// plates layout, or a device's values the member would have to convert.
    pub(crate) fn new(kind: NetpbmKind, layout: &Layout, space: &BitmapSpace) -> Option<Self> {
        let format = layout.format.narrow();
        let target = match kind {
            NetpbmKind::Pbm(_) | NetpbmKind::Pgm => PixelFormat::Gray8,
            NetpbmKind::Ppm => PixelFormat::Rgb8,
            NetpbmKind::Pkm(_) => PixelFormat::CmykA8,
            NetpbmKind::Pam => match format {
                PixelFormat::Gray8 => PixelFormat::Gray8,
                PixelFormat::GrayA8 => PixelFormat::GrayA8,
                PixelFormat::Rgb8 | PixelFormat::Bgr8 => PixelFormat::Rgb8,
                PixelFormat::Rgba8 | PixelFormat::Bgra8 | PixelFormat::LabA8 => PixelFormat::Rgba8,
                PixelFormat::CmykA8 => PixelFormat::CmykA8,
                _ => return None,
            },
        };
        if matches!(format, PixelFormat::Plates { .. }) {
            return None;
        }
        if let BitmapSpace::Device { data_space, .. } = space {
            let family: &[u8; 4] = match target {
                PixelFormat::Gray8 | PixelFormat::GrayA8 => b"GRAY",
                PixelFormat::Rgb8 | PixelFormat::Rgba8 => b"RGB ",
                _ => b"CMYK",
            };
            if data_space != family {
                return None;
            }
        }
        let samples = match kind {
            NetpbmKind::Pbm(_) => NetpbmSamples::Pbm,
            NetpbmKind::Pgm => NetpbmSamples::Pgm,
            NetpbmKind::Ppm => NetpbmSamples::Ppm,
            NetpbmKind::Pkm(_) => NetpbmSamples::Pkm,
            NetpbmKind::Pam => NetpbmSamples::Pam(match target {
                PixelFormat::Gray8 => NetpbmColour::Grey,
                PixelFormat::GrayA8 => NetpbmColour::GreyAlpha,
                PixelFormat::Rgb8 => NetpbmColour::Rgb,
                PixelFormat::Rgba8 => NetpbmColour::Rgba,
                _ => NetpbmColour::CmykAlpha,
            }),
        };
        let (planes, screening) = match kind {
            NetpbmKind::Pbm(screening) => (1, Some(screening)),
            NetpbmKind::Pkm(screening) => (4, Some(screening)),
            _ => (0, None),
        };
        let (cell, diffusion) = match screening {
            Some(Screening::ErrorDiffusion) => (
                None,
                (0..planes).map(|_| Diffusion::new(layout.width)).collect(),
            ),
            Some(_) => (Some(Cell::default_screen()), Vec::new()),
            None => (None, Vec::new()),
        };
        Some(NetpbmRows {
            kind,
            target,
            samples,
            width: layout.width,
            row: 0,
            cell,
            diffusion,
        })
    }

    /// What the leaf writes these rows as.
    pub(crate) fn samples(&self) -> NetpbmSamples {
        self.samples
    }

    /// The picture's next rows, `layout`'s, as the member holds them; `None`
    /// where they are not a picture or the copy cannot be allocated.
    pub(crate) fn next<'a>(&mut self, layout: &Layout, data: &'a [u8]) -> Option<Made<'a>> {
        if layout.format.is_wide() {
            // Sixteen bits: the top bytes, the 8-bit render's.
            let (narrow, bytes) = top_bytes(layout, data)?;
            let made = self.next(&narrow, &bytes)?;
            return Some(Made {
                stride: made.stride,
                data: Cow::Owned(made.data.into_owned()),
            });
        }
        if !layout.is_picture(data.len()) || layout.width != self.width {
            return None;
        }
        // Rows already in the member's layout, straight, are handed through
        // as they stand, padding and all; the leaf writes none of the
        // padding.
        let straight = !(layout.premultiplied && layout.format.has_alpha());
        let converted = if layout.format == self.target && straight {
            Made {
                stride: layout.stride,
                data: Cow::Borrowed(data),
            }
        } else {
            let (made, bytes) = toolbox::convert(layout, data, self.target, false)?;
            Made {
                stride: made.stride,
                data: Cow::Owned(bytes),
            }
        };
        let made = match self.kind {
            NetpbmKind::Pbm(_) => self.screened(&converted, layout.height, 1)?,
            NetpbmKind::Pkm(_) => self.screened(&converted, layout.height, 4)?,
            NetpbmKind::Pgm | NetpbmKind::Ppm | NetpbmKind::Pam => converted,
        };
        self.row = self.row.saturating_add(layout.height);
        Some(made)
    }

    /// `rows` rows of grey (`planes` 1, `Gray8`) or ink (`planes` 4,
    /// `CmykA8`), `stride` bytes apart, halftoned a plane at a time from the
    /// picture row [`NetpbmRows::row`]: packed bits for PBM, and a byte a
    /// sample, 0 or 1, for the inkmap.
    fn screened(&mut self, rows: &Made<'_>, height: u32, planes: usize) -> Option<Made<'static>> {
        let width = self.width as usize;
        let packed = halftone::row_bytes(self.width);
        let out_row = if planes == 1 { packed } else { width * 4 };
        let mut out = Vec::new();
        out.try_reserve_exact(out_row.checked_mul(height as usize)?)
            .ok()?;
        let pixel = if planes == 1 { 1 } else { 5 };
        let mut grey = vec![0u8; width];
        let mut bits: Vec<Vec<u8>> = vec![Vec::new(); planes];
        for y in 0..height as usize {
            let at = y.checked_mul(rows.stride)?;
            let row = rows
                .data
                .get(at..at.checked_add(width.checked_mul(pixel)?)?)?;
            let picture_row = self.row.saturating_add(y as u32);
            for (plane, plane_bits) in bits.iter_mut().enumerate() {
                for (x, slot) in grey.iter_mut().enumerate() {
                    let sample = row.get(x * pixel + plane).copied().unwrap_or(0);
                    // A plane of ink is the light it leaves: its grey is
                    // `255 − ink`, black where the ink is.
                    *slot = if planes == 1 { sample } else { 255 - sample };
                }
                *plane_bits = match (&self.cell, self.diffusion.get_mut(plane)) {
                    // The default screen repeats every 16 rows from the page
                    // frame's origin, so the phase is the row's remainder.
                    (Some(cell), _) => {
                        halftone::screen(&grey, self.width, 1, (0, (picture_row % 16) as i32), cell)
                    }
                    (None, Some(diffusion)) => diffusion.rows(&grey, 1),
                    (None, None) => return None,
                };
            }
            if planes == 1 {
                out.extend_from_slice(bits.first()?);
            } else {
                for x in 0..width {
                    for plane in &bits {
                        let set = plane
                            .get(x / 8)
                            .is_some_and(|byte| byte & (0x80 >> (x % 8)) != 0);
                        out.push(u8::from(set));
                    }
                }
            }
        }
        Some(Made {
            stride: out_row,
            data: Cow::Owned(out),
        })
    }
}

/// A sixteen-bit picture's top bytes in its 8-bit format, packed, its
/// premultiplied flag kept: the 8-bit render's bytes
/// (`docs/design/sixteen-bit.md`).
pub(crate) fn top_bytes(layout: &Layout, data: &[u8]) -> Option<(Layout, Vec<u8>)> {
    let format = layout.format.narrow();
    let row = (layout.width as usize).checked_mul(format.components())?;
    let mut out = Vec::new();
    out.try_reserve_exact(row.checked_mul(layout.height as usize)?)
        .ok()?;
    for y in 0..layout.height as usize {
        let start = y.checked_mul(layout.stride)?;
        let wide = data.get(start..start.checked_add(row.checked_mul(2)?)?)?;
        out.extend(wide.iter().step_by(2));
    }
    Some((
        Layout {
            format,
            width: layout.width,
            height: layout.height,
            stride: row,
            premultiplied: layout.premultiplied,
        },
        out,
    ))
}
