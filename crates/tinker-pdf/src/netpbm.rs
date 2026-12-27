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
//! in a call, and [`Converter`] carries the one state that does read them,
//! the halftone's, from one call to the next. [`NetpbmSink`] is that, a band
//! at a time: a page rendered in bands ([`crate::Page::render_into`]) written
//! as a member through `tinker_pdf_filters::NetpbmWriter` as the bands
//! arrive, the file [`Bitmap::to_netpbm`] writes for the page drawn whole.

use std::borrow::Cow;
use std::io::{self, Write};

use tinker_pdf_filters::{
    netpbm_encode, NetpbmColour, NetpbmLayout, NetpbmRows, NetpbmSamples, NetpbmSource,
    NetpbmWriter,
};
use tinker_pdf_raster::halftone::{self, Cell, Diffusion};
use tinker_pdf_raster::toolbox::{self, Layout};

use crate::{Band, BandSink, BandedPage, Bilevel, Bitmap, BitmapSpace, PixelFormat, Screening};

/// A member of the Netpbm family ([`Bitmap::to_netpbm`]): the raw form of
/// each, a byte a sample.
///
/// The member of the family that has room for what a picture is:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{Bitmap, NetpbmKind, PixelFormat, Screening};
///
/// let kind = |bitmap: &Bitmap| match bitmap.format {
///     _ if bitmap.is_monochrome() == Some(true) => NetpbmKind::Pbm(Screening::OrderedDither),
///     PixelFormat::Gray8 => NetpbmKind::Pgm,
///     PixelFormat::Rgb8 => NetpbmKind::Ppm,
///     _ => NetpbmKind::Pam,
/// };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let bitmap = page.render(&RenderOptions::default());
/// let file = bitmap.to_netpbm(kind(&bitmap)).ok_or("no picture")?;
/// assert!(file.starts_with(b"P6\n200 100\n255\n"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
    ///
    /// A page for a program that reads greys and no more:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::NetpbmKind;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let file =
    ///     page.render(&RenderOptions::default()).to_netpbm(NetpbmKind::Pgm).ok_or("empty")?;
    /// let (header, greys) = file.split_at(file.len() - 200 * 100);
    /// assert_eq!(header, b"P5\n200 100\n255\n");
    /// assert_eq!((greys[0], greys[199]), (0, 255));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_netpbm(&self, kind: NetpbmKind) -> Option<Vec<u8>> {
        let layout = self.layout();
        let mut rows = Converter::new(kind, &layout, &self.space)?;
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
    ///
    /// A page of black and white, a bit for each of its pixels:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, Screening};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(16.0, 2.0, |page| page.raw(b"0 0 8 2 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let page = page.render_bilevel(&RenderOptions::default(), Screening::OrderedDither);
    /// assert_eq!(page.to_pbm().as_deref(), Some(&b"P4\n16 2\n\xFF\0\xFF\0"[..]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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

/// **A sink writing a Netpbm file** of `kind` into `W` as the bands of a page
/// rendered in bands arrive ([`crate::Page::render_into`]), through
/// `tinker_pdf_filters::NetpbmWriter`: the header at [`BandSink::begin`] and
/// each band's rows as the member holds them as the band is handed over. The
/// file is [`Bitmap::to_netpbm`]'s for the page the bands make up, byte for
/// byte: each band is re-expressed as `to_netpbm` re-expresses a bitmap, a
/// pixel at a time, into a copy of its rows where it converts and handed
/// through as it stands where it is the member's layout already, and the
/// halftone of PBM and the inkmap carries its state from band to band — an
/// ordered dither's phase, each row's counted from the first row the sink is
/// handed, which for a page is the page frame's first, as `to_netpbm` counts
/// a bitmap's; and an error diffusion's carried error, a plane each — so
/// every row is screened once, in the order and with the state the whole
/// picture's screening has.
/// What `to_netpbm` writes no file of — plates, a destination's values in
/// another model, a page with no pixels — `begin` refuses with an
/// `io::Error` of kind `InvalidInput`.
///
/// A band is made and written a row at a time, so what it keeps is one row
/// where it converts, and between bands the halftone's state alone
/// (`docs/design/banded-output.md`, "Netpbm in bands").
///
/// A large page handed to another program as it is drawn:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{NetpbmKind, NetpbmSink};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let pipe = Vec::new();
/// let mut sink = NetpbmSink::new(NetpbmKind::Ppm, pipe);
/// page.render_into(&RenderOptions::default(), 16, &mut sink)?;
/// let whole = page.render(&RenderOptions::default()).to_netpbm(NetpbmKind::Ppm);
/// assert_eq!(Some(sink.into_inner()), whole);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct NetpbmSink<W: Write> {
    kind: NetpbmKind,
    out: W,
    writer: Option<NetpbmWriter>,
    rows: Option<Converter>,
    /// The page `begin` was told of: each band's layout.
    page: Option<BandedPage>,
    /// What a call appends, written to `out` before it returns.
    chunk: Vec<u8>,
}

impl<W: Write> NetpbmSink<W> {
    /// A sink writing the page as `kind` into `out`.
    pub fn new(kind: NetpbmKind, out: W) -> NetpbmSink<W> {
        NetpbmSink {
            kind,
            out,
            writer: None,
            rows: None,
            page: None,
            chunk: Vec::new(),
        }
    }

    /// The writer the file went into.
    pub fn into_inner(self) -> W {
        self.out
    }

    /// Writes what the last call appended to `out`.
    fn drain(&mut self) -> io::Result<()> {
        self.out.write_all(&self.chunk)?;
        self.chunk.clear();
        Ok(())
    }
}

impl<W: Write> core::fmt::Debug for NetpbmSink<W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NetpbmSink")
            .field("kind", &self.kind)
            .field("page", &self.page)
            .field("writing", &self.writer.is_some())
            .finish_non_exhaustive()
    }
}

impl<W: Write> BandSink for NetpbmSink<W> {
    fn begin(&mut self, page: &BandedPage) -> io::Result<()> {
        let layout = Layout {
            format: page.format,
            width: page.width,
            height: page.height,
            stride: page.width as usize * page.format.pixel_bytes(),
            premultiplied: page.premultiplied,
        };
        let rows = Converter::new(self.kind, &layout, &page.space).ok_or_else(|| {
            refused("the page's components are none this member holds as they are")
        })?;
        let writer = NetpbmWriter::new(
            &NetpbmLayout {
                width: page.width,
                height: page.height,
                samples: rows.samples(),
            },
            &mut self.chunk,
        )
        .map_err(refused)?;
        self.drain()?;
        self.writer = Some(writer);
        self.rows = Some(rows);
        self.page = Some(page.clone());
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
        let (Some(writer), Some(rows), Some(page)) =
            (self.writer.as_mut(), self.rows.as_mut(), self.page.as_ref())
        else {
            return Err(refused("a band before the page began"));
        };
        // A row at a time, each written out before the next: the sink holds
        // one row of its member's samples where it converts, and the
        // halftone's state, and nothing of a band.
        let layout = Layout {
            format: page.format,
            width: page.width,
            height: 1,
            stride: band.stride,
            premultiplied: page.premultiplied,
        };
        for row in 0..band.rows as usize {
            let at = row.saturating_mul(band.stride);
            let made = rows
                .next(&layout, band.data.get(at..).unwrap_or(&[]))
                .ok_or_else(|| refused("the band does not hold the rows it says"))?;
            writer
                .rows(
                    &NetpbmRows {
                        rows: 1,
                        stride: made.stride,
                        data: &made.data,
                    },
                    &mut self.chunk,
                )
                .map_err(refused)?;
            let (out, chunk) = (&mut self.out, &mut self.chunk);
            out.write_all(chunk)?;
            chunk.clear();
        }
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        let writer = self
            .writer
            .take()
            .ok_or_else(|| refused("the end of a page that did not begin"))?;
        writer.finish().map_err(refused)?;
        self.rows = None;
        self.page = None;
        self.drain()?;
        self.out.flush()
    }
}

/// An error a sink returns for a page or a band it cannot write.
fn refused(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

/// The rows of a picture made into a member's samples: handed the picture's
/// rows from its first, in any number of calls, it makes each row as a call
/// handed every row at once would, carrying the halftone's state — an
/// ordered dither's phase and an error diffusion's carried error — from one
/// call to the next.
pub(crate) struct Converter {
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

impl Converter {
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
        Some(Converter {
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
    /// picture row [`Converter::row`]: packed bits for PBM, and a byte a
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
