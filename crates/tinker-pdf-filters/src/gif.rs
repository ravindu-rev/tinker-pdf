//! GIF — CompuServe's Graphics Interchange Format, 87a and 89a, as a
//! *container* decoder.
//!
//! No PDF stream is ever a GIF file, so this is not a `/Filter`. It is here
//! for `bmp.rs`'s reason: the tier-4 archive row names GIF as a format a comic
//! page arrived in and became a placeholder for, and EPUB 3.3 §3.2 makes it a
//! core media type an `<img>` may name.
//!
//! Written from the GIF89a specification (CompuServe, 31 July 1990), which is
//! a superset of 87a; section numbers below are its own.
//!
//! # Why `lzw.rs` is not reused
//!
//! PDF's `/LZWDecode` and TIFF's LZW are one coding: 256 roots, codes packed
//! most significant bit first, width switched one code early. GIF's differs in
//! all three places that matter (Appendix F): the number of roots is
//! `2^code size` from the image data's own first byte, anything from 2 to 256;
//! codes are packed **least** significant bit first into 255-byte sub-blocks;
//! and the width grows when the table reaches `2^width` rather than one before
//! it. `tiff.rs`'s old-style transcoder repacks LSB-first codes into
//! `lzw.rs`'s form, but it assumes 256 roots and TIFF's own width rule, so it
//! would mis-size every code of a GIF whose table is not 256 entries. The
//! dictionary below is thirty lines and exists once, for GIF.
//!
//! # The decisions a GIF forces, each taken once
//!
//! - **The first frame is the picture**, to [`gif_decode`]. A GIF may hold any
//!   number of images and a Netscape looping extension that animates them; a
//!   page is one picture and the first image is the one every viewer shows
//!   before any timer runs. Later images are not decoded there, and
//!   [`Warning::GifFramesIgnored`] says there were some — `tiff.rs`'s
//!   `TiffExtraPagesIgnored` for the same reason. [`gif_frames`] has every one
//!   of them, as the screen is with it: §23's disposal of the image before it
//!   done, and its own pixels over what that left, but for those at its
//!   transparent index, where "the corresponding pixel of the display device is
//!   not modified". An area restored "to background color" is what the still
//!   picture has beside its image ([`Screen::uncovered`]).
//! - **Interlaced rows are put back in order** (§20.c's four passes, every
//!   8th row from 0, every 8th from 4, every 4th from 2, every 2nd from 1).
//! - **The canvas is the logical screen** (§18), and a first image smaller
//!   than it leaves pixels uncovered. §18 says what they are: "the Background
//!   Color is the color used for those pixels on the screen that are not
//!   covered by an image", an index into the global table. When the image
//!   carries a local table the two palettes cannot share one index space, so
//!   that picture is expanded to RGBA; and with no global table the
//!   background index "is meaningless" (§18 again), so uncovered pixels are
//!   transparent. Part of an image outside the screen is clipped, with
//!   [`Warning::GifFrameOutsideScreen`].
//! - **A transparent index stays an index.** The graphic control extension's
//!   transparency flag (§23) names one index every pixel carrying it is fully
//!   transparent at, which [`ImagePixels::Indexed`]'s `transparent` carries
//!   and PDF's colour-key `/Mask` expresses exactly — no second image needed.
//! - **An index past the active table is black**, with
//!   [`Warning::GifPaletteIndexOutOfRange`]; the table is padded to 256
//!   entries so the index addresses something (`png.rs`'s bargain).

use crate::animation::{Canvas, Spent};
use crate::raster::ImagePixels;
use crate::{Limits, Warning, Warnings, MAX_ANIMATION_SAMPLES};

// --- the budget ---------------------------------------------------------

/// Samples in **either** of the two buffers a decode makes, each charged on
/// its own before it exists: the canvas, `width x height x` one for an
/// indexed picture or four for one that had to be expanded; and the first
/// image's own indices, `width x height` bytes from its descriptor, which the
/// LZW stage writes before any of them is placed on the canvas.
///
/// | | Samples |
/// | --- | --- |
/// | The most any fixture in this crate spends | 960 — Pillow's interlaced 40 x 24, indexed |
/// | A comic page: 2000 x 3000, expanded | 24 000 000 |
/// | **This cap** | **67 108 864** |
///
/// `MAX_PNG_SAMPLES`'s `1 << 26`, for its arithmetic. GIF's fields are 16-bit,
/// and three of them reach past it from a few bytes. A logical screen asks for
/// up to 65 535 x 65 535 x 4 from thirteen. A screen left at zero makes the
/// canvas the image's own extent, `left + width` by `top + height`, which is
/// up to 131 070 a side and about 6.9 x 10^10 samples expanded. And the image
/// descriptor's size is not bounded by the screen at all: a one-pixel screen
/// over a 65 535 x 4 096 image is 268 million indices from thirty-five bytes,
/// which is what this cap missed until the descriptor was charged too.
///
/// **Reachable**: `an_image_past_the_sample_cap_is_refused_before_it_allocates`
/// builds the thirteen bytes, `a_zero_screen_is_charged_at_the_image_extent`
/// the zero screen, and
/// `an_image_descriptor_past_the_cap_is_refused_before_it_allocates` the
/// thirty-five.
pub const MAX_GIF_SAMPLES: u64 = 1 << 26;

/// §20's "the largest code a table may hold is 4095": twelve bits.
const MAX_CODES: usize = 4096;

// --- the refusals -------------------------------------------------------

/// Why a GIF was refused outright.
///
/// Damage that costs *pixels* — image data that stops early, a code the table
/// does not hold yet — is a [`Warning`] and leaves a partial raster (ruling 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifError {
    /// The first six bytes are neither `GIF87a` nor `GIF89a`.
    NotGif,
    /// The logical screen descriptor or a colour table is cut off.
    TruncatedHeader,
    /// The file ends, or reaches its trailer, before any image descriptor:
    /// there is no picture, as distinct from a damaged one.
    NoImage,
    /// A zero image width or height, on the first image or on a logical screen
    /// it cannot stand in for.
    BadDimensions { width: u16, height: u16 },
    /// Neither a local nor a global colour table. §18 lets a decoder supply a
    /// system default; a guessed palette is a guessed picture, so this one
    /// does not.
    NoColourTable,
    /// An LZW minimum code size outside 1 to 8. The roots are the indices, and
    /// an index is a byte.
    BadCodeSize(u8),
    /// [`MAX_GIF_SAMPLES`] would be spent by the canvas or by the image's own
    /// indices, or [`MAX_ANIMATION_SAMPLES`] by the frames so far and one more.
    /// Refused before any buffer exists.
    TooManySamples { samples: u64, max: u64 },
    /// The canvas, or the image's own indices, would be larger than the
    /// caller's own [`Limits::max_output`].
    ExceedsOutputLimit { bytes: u64, limit: usize },
}

impl core::fmt::Display for GifError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotGif => f.write_str("not a GIF: no GIF87a or GIF89a signature"),
            Self::TruncatedHeader => f.write_str("the GIF screen descriptor or a table is cut off"),
            Self::NoImage => f.write_str("a GIF with no image in it"),
            Self::BadDimensions { width, height } => {
                write!(f, "GIF dimensions {width} x {height}")
            }
            Self::NoColourTable => f.write_str("a GIF image with no colour table"),
            Self::BadCodeSize(size) => write!(f, "GIF LZW minimum code size {size}"),
            Self::TooManySamples { samples, max } => {
                write!(f, "{samples} samples, ceiling is {max}")
            }
            Self::ExceedsOutputLimit { bytes, limit } => {
                write!(f, "{bytes} bytes of raster, caller's ceiling is {limit}")
            }
        }
    }
}

impl std::error::Error for GifError {}

// --- what comes out -----------------------------------------------------

/// The first image of a GIF on its logical screen, or the screen as it is with
/// one of its later ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GifImage {
    pub width: u32,
    pub height: u32,
    /// Indexed with the transparent index the graphic control extension named,
    /// or RGBA when a local table and an uncovered background could not share
    /// one index space. A frame of [`gif_frames`] is RGB, or RGBA where any
    /// pixel of the screen is still nothing's.
    pub pixels: ImagePixels,
    /// False when the image data ended before the image did, and for a frame
    /// when any that is still to be seen on the screen did.
    pub complete: bool,
    /// Typed leniency records (ruling 10), deduplicated.
    pub warnings: Vec<Warning>,
}

/// What an image may count on before it: §18's logical screen descriptor, and
/// §19's global table.
#[derive(Clone, Copy)]
struct Screen<'a> {
    width: usize,
    height: usize,
    background: u8,
    global: Option<&'a [u8]>,
}

impl Screen<'_> {
    /// The canvas: the logical screen, or — for a writer that left it at zero —
    /// the image's own extent.
    fn canvas(&self, frame: &Frame<'_>) -> (usize, usize) {
        if self.width == 0 || self.height == 0 {
            (frame.left + frame.width, frame.top + frame.height)
        } else {
            (self.width, self.height)
        }
    }

    /// What a pixel of the screen is that no image covers, `frame` being the
    /// file's first: beside it in the still picture, and in the area of any image
    /// once it is "restored to background color" (§23), which is one background.
    ///
    /// §18 has it be the background colour, which is an index into the global
    /// table: without that table it is meaningless, and the pixel is nothing. An
    /// image in the global table shares its indices with the background, which
    /// is nothing too where its index is the one that is not drawn, and black
    /// where it is past the end of the table. An image in a table of its own
    /// shares none, and a background past the end is no colour.
    fn uncovered(&self, control: Control, frame: &Frame<'_>) -> [u8; 4] {
        let at = usize::from(self.background) * 3;
        let colour = self.global.map(|global| global.get(at..at + 3));
        match (colour, frame.local) {
            (None, _) | (Some(None), Some(_)) => [0; 4],
            (_, None) if control.transparent == Some(self.background) => [0; 4],
            (Some(Some(&[r, g, b])), _) => [r, g, b, 255],
            _ => [0, 0, 0, 255],
        }
    }
}

/// §23: what the graphic control extension before an image says of it.
#[derive(Clone, Copy, Default)]
struct Control {
    transparent: Option<u8>,
    /// What is done with the image before the next is drawn: 2 to restore its
    /// area to the background colour, 3 to what was there before it, and for any
    /// other to leave it, 4 to 7 being "to be defined".
    disposal: u8,
}

/// An image descriptor and everything it needs.
struct Frame<'a> {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    interlaced: bool,
    /// RGB triples; `None` when the image uses the global table.
    local: Option<&'a [u8]>,
    code_size: u8,
    /// The concatenated sub-blocks.
    data: Vec<u8>,
    /// Whether the sub-block chain ended with its terminator.
    whole: bool,
}

/// A cursor over the file.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        let lo = self.u8()?;
        let hi = self.u8()?;
        Some(u16::from_le_bytes([lo, hi]))
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    /// Skips a chain of data sub-blocks (§15). Returns false when it ran off
    /// the end of the file.
    fn skip_sub_blocks(&mut self) -> bool {
        loop {
            let Some(len) = self.u8() else {
                return false;
            };
            if len == 0 {
                return true;
            }
            if self.take(usize::from(len)).is_none() {
                self.at = self.bytes.len();
                return false;
            }
        }
    }

    /// Concatenates a chain of sub-blocks, and says whether it was whole.
    fn sub_blocks(&mut self) -> (Vec<u8>, bool) {
        let mut out = Vec::new();
        loop {
            let Some(len) = self.u8() else {
                return (out, false);
            };
            if len == 0 {
                return (out, true);
            }
            match self.take(usize::from(len)) {
                Some(block) => out.extend_from_slice(block),
                None => {
                    out.extend_from_slice(self.bytes.get(self.at..).unwrap_or(&[]));
                    self.at = self.bytes.len();
                    return (out, false);
                }
            }
        }
    }
}

/// [`MAX_GIF_SAMPLES`] and the caller's ceiling, charged on one buffer about
/// to be made.
fn charge(samples: u64, limits: &Limits) -> Result<(), GifError> {
    if samples > MAX_GIF_SAMPLES {
        return Err(GifError::TooManySamples {
            samples,
            max: MAX_GIF_SAMPLES,
        });
    }
    if samples > limits.max_output as u64 {
        return Err(GifError::ExceedsOutputLimit {
            bytes: samples,
            limit: limits.max_output,
        });
    }
    Ok(())
}

/// A colour table of `2^(size + 1)` RGB triples (§18, §20).
fn table<'a>(r: &mut Reader<'a>, packed: u8) -> Option<&'a [u8]> {
    let entries = 2usize << (packed & 0x07);
    r.take(entries * 3)
}

// --- the entry point ----------------------------------------------------

/// Header, logical screen, the first image, and the pixels.
///
/// # Errors
/// Any [`GifError`].
pub fn gif_decode(bytes: &[u8], limits: &Limits) -> Result<GifImage, GifError> {
    gif_decode_counted(bytes, limits).0
}

/// [`gif_decode`], and the steps it took (`docs/design/resource-exhaustion.md`,
/// "The counters"): each LZW code read and each byte of the picture
/// returned.
pub fn gif_decode_counted(bytes: &[u8], limits: &Limits) -> (Result<GifImage, GifError>, u64) {
    let mut steps = 0u64;
    let image = decode_with(bytes, limits, &mut steps);
    (image, steps)
}

/// Every image of a GIF, as the screen is with it: composited on the ones
/// before it by §23's rules, one at a time and in the file's order.
///
/// Of a whole file the first is the picture that [`gif_decode`] gives. An image
/// that cannot be decoded is its [`GifError`], and the ones after it go on
/// without it; past [`MAX_ANIMATION_SAMPLES`] the error is
/// [`GifError::TooManySamples`] with that bound, and nothing comes after it.
///
/// # Errors
/// [`GifError::NotGif`] and [`GifError::TruncatedHeader`], and those of a screen
/// too large to composite on.
pub fn gif_frames<'a>(bytes: &'a [u8], limits: &Limits) -> Result<GifFrames<'a>, GifError> {
    let (reader, screen) = open(bytes)?;
    charge(area(screen.width, screen.height).saturating_mul(4), limits)?;
    Ok(GifFrames {
        reader,
        screen,
        limits: *limits,
        canvas: None,
        background: [0; 4],
        spent: Spent::default(),
    })
}

/// How many images a GIF has, whether or not any of them can be decoded: the
/// descriptors that [`gif_frames`] goes through. Nought for what is no GIF.
#[must_use]
pub fn gif_frame_count(bytes: &[u8]) -> usize {
    let Ok((mut reader, _)) = open(bytes) else {
        return 0;
    };
    core::iter::from_fn(|| next_image(&mut reader)).count()
}

/// The images of a GIF, each composited on the ones before it ([`gif_frames`]).
pub struct GifFrames<'a> {
    reader: Reader<'a>,
    screen: Screen<'a>,
    limits: Limits,
    /// Made with the first image that has a size, which decides the background.
    canvas: Option<Canvas>,
    background: [u8; 4],
    spent: Spent,
}

impl Iterator for GifFrames<'_> {
    type Item = Result<GifImage, GifError>;

    fn next(&mut self) -> Option<Self::Item> {
        let drawn = match next_image(&mut self.reader)? {
            Ok((control, frame)) => self.draw(control, &frame),
            Err(error) => Err(error),
        };
        if let Err(GifError::TooManySamples { max, .. }) = drawn {
            if max == MAX_ANIMATION_SAMPLES {
                self.reader.at = self.reader.bytes.len();
            }
        }
        Some(drawn)
    }
}

impl GifFrames<'_> {
    fn draw(&mut self, control: Control, frame: &Frame<'_>) -> Result<GifImage, GifError> {
        let (width, height) = self.screen.canvas(frame);
        if let Some(canvas) = &mut self.canvas {
            canvas.dispose();
        }
        if frame.width == 0 || frame.height == 0 || width == 0 || height == 0 {
            return Err(GifError::BadDimensions {
                width: frame.width as u16,
                height: frame.height as u16,
            });
        }
        let own = area(frame.width, frame.height);
        let first = self.canvas.is_none();
        let canvas = match &mut self.canvas {
            Some(canvas) => canvas,
            None => {
                charge(area(width, height).saturating_mul(4), &self.limits)?;
                self.background = self.screen.uncovered(control, frame);
                self.canvas
                    .insert(Canvas::new(width, height, self.background))
            }
        };
        let (width, height) = canvas.size();
        self.spent
            .frame(area(width, height), own)
            .map_err(|samples| GifError::TooManySamples {
                samples,
                max: MAX_ANIMATION_SAMPLES,
            })?;

        let rect = canvas.rect((frame.left, frame.top), (frame.width, frame.height));
        match control.disposal {
            2 => canvas.fill_after(rect, self.background),
            3 => canvas.restore_after(rect),
            _ => {}
        }
        // What is refused from here on is not drawn, and is missed.
        canvas.drawn(rect, false, false);
        let table = frame.local.or(self.screen.global);
        let table = table.ok_or(GifError::NoColourTable)?;
        charge(own, &self.limits)?;
        if !(1..=8).contains(&frame.code_size) {
            return Err(GifError::BadCodeSize(frame.code_size));
        }
        let mut w = Warnings::default();
        if frame.left + frame.width > width || frame.top + frame.height > height {
            w.push(Warning::GifFrameOutsideScreen);
        }
        let (indices, produced) = indices_of(frame, table.len() / 3, &mut w);
        let rows = row_order(frame.height, frame.interlaced);
        if first {
            // The background is beside the still picture and not under it: what
            // its image does not draw, nothing does.
            canvas.fill(rect, [0; 4]);
        }
        let mut covering = true;
        for (n, &index) in indices.iter().take(produced).enumerate() {
            if control.transparent == Some(index) {
                covering = false;
                continue;
            }
            let x = frame.left + n % frame.width;
            let y = frame.top.saturating_add(rows_at(&rows, n / frame.width));
            if let Some(pixel) = canvas.pixel(x, y) {
                let [r, g, b] = colour(table, index);
                *pixel = [r, g, b, 255];
            }
        }
        canvas.drawn(rect, produced >= indices.len(), covering);
        Ok(GifImage {
            width: width as u32,
            height: height as u32,
            pixels: canvas.picture(),
            complete: canvas.whole(),
            warnings: w.into_vec(),
        })
    }
}

fn area(width: usize, height: usize) -> u64 {
    (width as u64).saturating_mul(height as u64)
}

/// An entry of a colour table, black for one past its end.
fn colour(table: &[u8], index: u8) -> [u8; 3] {
    let at = usize::from(index) * 3;
    match table.get(at..at + 3) {
        Some(&[r, g, b]) => [r, g, b],
        _ => [0; 3],
    }
}

/// The signature, the logical screen and the global table (§17 to §19), and the
/// file from there on.
fn open(bytes: &[u8]) -> Result<(Reader<'_>, Screen<'_>), GifError> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Err(GifError::NotGif);
    }
    let mut r = Reader { bytes, at: 6 };

    // §18, the logical screen descriptor.
    let screen_w = r.u16().ok_or(GifError::TruncatedHeader)?;
    let screen_h = r.u16().ok_or(GifError::TruncatedHeader)?;
    let packed = r.u8().ok_or(GifError::TruncatedHeader)?;
    let background = r.u8().ok_or(GifError::TruncatedHeader)?;
    let _aspect = r.u8().ok_or(GifError::TruncatedHeader)?;
    let global = if packed & 0x80 != 0 {
        Some(table(&mut r, packed).ok_or(GifError::TruncatedHeader)?)
    } else {
        None
    };
    let screen = Screen {
        width: usize::from(screen_w),
        height: usize::from(screen_h),
        background,
        global,
    };
    Ok((r, screen))
}

/// The next image of the file with what is said of it, or `None` where the
/// trailer (§27), anything that is no block, or the end of the file comes first.
fn next_image<'a>(r: &mut Reader<'a>) -> Option<Result<(Control, Frame<'a>), GifError>> {
    // A graphic control extension applies to the next image only (§23), so only
    // the last one before it counts.
    let mut control = Control::default();
    loop {
        match r.u8()? {
            // §24, extension introducer.
            0x21 => match r.u8()? {
                0xF9 => {
                    // §23: a four-byte block — packed fields, delay, index.
                    let (data, _) = r.sub_blocks();
                    if let (Some(&flags), Some(&index)) = (data.first(), data.get(3)) {
                        control = Control {
                            transparent: (flags & 1 != 0).then_some(index),
                            disposal: (flags >> 2) & 0x07,
                        };
                    }
                }
                label => {
                    // §25's plain text is a graphic too, and is what the
                    // extension before it is of.
                    if label == 0x01 {
                        control = Control::default();
                    }
                    if !r.skip_sub_blocks() {
                        return None;
                    }
                }
            },
            // §20, image separator.
            0x2C => {
                return match read_frame(r) {
                    Ok(frame) => Some(Ok((control, frame))),
                    // The descriptor itself is cut short.
                    Err(GifError::NoImage) => None,
                    Err(error) => Some(Err(error)),
                };
            }
            _ => return None,
        }
    }
}

fn decode_with(bytes: &[u8], limits: &Limits, steps: &mut u64) -> Result<GifImage, GifError> {
    let (mut r, screen) = open(bytes)?;
    let mut w = Warnings::default();
    let (control, frame) = next_image(&mut r).ok_or(GifError::NoImage)??;
    let Control { transparent, .. } = control;
    let Screen {
        background, global, ..
    } = screen;

    // Is there another image after this one? Walked rather than decoded, and
    // only to say that the file is an animation this build draws the first
    // frame of.
    if another_image_follows(&mut r) {
        w.push(Warning::GifFramesIgnored);
    }

    let (canvas_w, canvas_h) = screen.canvas(&frame);
    if frame.width == 0 || frame.height == 0 || canvas_w == 0 || canvas_h == 0 {
        return Err(GifError::BadDimensions {
            width: frame.width as u16,
            height: frame.height as u16,
        });
    }
    if frame.left + frame.width > canvas_w || frame.top + frame.height > canvas_h {
        w.push(Warning::GifFrameOutsideScreen);
    }
    let covers =
        frame.left == 0 && frame.top == 0 && frame.width >= canvas_w && frame.height >= canvas_h;

    let active = frame.local.or(global).ok_or(GifError::NoColourTable)?;
    // A local table with pixels it does not cover: two index spaces, one
    // canvas, so the picture has to be expanded.
    let expand = frame.local.is_some() && !covers;
    let components: u64 = if expand { 4 } else { 1 };
    // Two buffers, and each is charged before either exists: the canvas at
    // the components it comes back in, and the image's own indices — one
    // byte each, which is what the LZW stage writes before any is placed,
    // sized by the descriptor whatever the screen is.
    charge(
        (canvas_w as u64)
            .saturating_mul(canvas_h as u64)
            .saturating_mul(components),
        limits,
    )?;
    charge(
        (frame.width as u64).saturating_mul(frame.height as u64),
        limits,
    )?;
    if !(1..=8).contains(&frame.code_size) {
        return Err(GifError::BadCodeSize(frame.code_size));
    }

    let entries = active.len() / 3;
    let (decoded, produced) = indices_of(&frame, entries, &mut w);
    let complete = produced >= decoded.len();
    let rows = row_order(frame.height, frame.interlaced);

    let pixels = if expand {
        let back = screen.uncovered(control, &frame);
        let mut out = vec![0u8; canvas_w * canvas_h * 4];
        if back != [0; 4] {
            for px in out.chunks_exact_mut(4) {
                px.copy_from_slice(&back);
            }
        }
        for (i, &index) in decoded.iter().enumerate() {
            let x = frame.left + i % frame.width;
            let y = frame.top.saturating_add(rows_at(&rows, i / frame.width));
            if x >= canvas_w || y >= canvas_h {
                continue;
            }
            let at = (y * canvas_w + x) * 4;
            let colour = if transparent == Some(index) {
                [0, 0, 0, 0]
            } else {
                let c = usize::from(index) * 3;
                match active.get(c..c + 3) {
                    Some(&[r_, g_, b_]) => [r_, g_, b_, 255],
                    _ => [0, 0, 0, 255],
                }
            };
            if let Some(slot) = out.get_mut(at..at + 4) {
                slot.copy_from_slice(&colour);
            }
        }
        ImagePixels::Rgba(out)
    } else {
        let mut indices = vec![background; canvas_w * canvas_h];
        for (i, &index) in decoded.iter().enumerate() {
            let x = frame.left + i % frame.width;
            let y = frame.top.saturating_add(rows_at(&rows, i / frame.width));
            if x >= canvas_w || y >= canvas_h {
                continue;
            }
            if let Some(slot) = indices.get_mut(y * canvas_w + x) {
                *slot = index;
            }
        }
        if !covers && usize::from(background) >= entries {
            w.push(Warning::GifPaletteIndexOutOfRange);
        }
        let mut palette = active.to_vec();
        // Padded with black to 256 entries, so every index addresses one.
        palette.resize(256 * 3, 0);
        ImagePixels::Indexed {
            palette,
            indices,
            transparent,
        }
    };

    w.step_len(pixels.data().len());
    *steps = w.steps();
    Ok(GifImage {
        width: canvas_w as u32,
        height: canvas_h as u32,
        pixels,
        complete,
        warnings: w.into_vec(),
    })
}

/// The image's own indices in the order the file has its rows, zero for any it
/// does not come to, and how many it does.
///
/// Its caller has charged them, and holds the code size inside §22's range.
fn indices_of(frame: &Frame<'_>, entries: usize, w: &mut Warnings) -> (Vec<u8>, usize) {
    let mut indices = vec![0u8; frame.width * frame.height];
    let produced = lzw(&frame.data, frame.code_size, &mut indices, w);
    if produced < indices.len() {
        w.push(Warning::TruncatedInput);
    } else if !frame.whole {
        // Every pixel arrived and the sub-block chain did not close: the file
        // ends where its image did, which a truncated trailer looks like.
        w.push(Warning::EarlyEod);
    }
    if indices.iter().any(|&i| usize::from(i) >= entries) {
        w.push(Warning::GifPaletteIndexOutOfRange);
    }
    (indices, produced)
}

/// §20: the image descriptor, its local table, and its data.
///
/// [`GifError::NoImage`] for a descriptor cut short, which is of no image yet.
/// After any error the reader is at the end of the file, since nothing says
/// where the next block would be.
fn read_frame<'a>(r: &mut Reader<'a>) -> Result<Frame<'a>, GifError> {
    let frame = image_block(r);
    if frame.is_err() {
        r.at = r.bytes.len();
    }
    frame
}

fn image_block<'a>(r: &mut Reader<'a>) -> Result<Frame<'a>, GifError> {
    let left = r.u16().ok_or(GifError::NoImage)?;
    let top = r.u16().ok_or(GifError::NoImage)?;
    let width = r.u16().ok_or(GifError::NoImage)?;
    let height = r.u16().ok_or(GifError::NoImage)?;
    let packed = r.u8().ok_or(GifError::NoImage)?;
    let local = if packed & 0x80 != 0 {
        Some(table(r, packed).ok_or(GifError::TruncatedHeader)?)
    } else {
        None
    };
    // §22: the image data opens with the LZW minimum code size.
    let code_size = r.u8().ok_or(GifError::NoImage)?;
    let (data, whole) = r.sub_blocks();
    Ok(Frame {
        left: usize::from(left),
        top: usize::from(top),
        width: usize::from(width),
        height: usize::from(height),
        interlaced: packed & 0x40 != 0,
        local,
        code_size,
        data,
        whole,
    })
}

/// Walks the blocks after the first image, looking for a second one.
fn another_image_follows(r: &mut Reader<'_>) -> bool {
    loop {
        match r.u8() {
            Some(0x21) => {
                if r.u8().is_none() || !r.skip_sub_blocks() {
                    return false;
                }
            }
            Some(0x2C) => return true,
            _ => return false,
        }
    }
}

/// Which raster row the `n`th stored row is, for §20.c's four passes.
fn row_order(height: usize, interlaced: bool) -> Vec<usize> {
    if !interlaced {
        return (0..height).collect();
    }
    let mut rows = Vec::with_capacity(height);
    for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        rows.extend((start..height).step_by(step));
    }
    rows
}

fn rows_at(rows: &[usize], stored: usize) -> usize {
    rows.get(stored).copied().unwrap_or(usize::MAX)
}

/// Appendix F's variable-length-code LZW, least significant bit first.
///
/// Writes into `out` and returns how many indices it produced. Stops at the
/// end-of-information code, at the end of the data, at a code the table does
/// not hold, or when `out` is full.
///
/// The four tables are indexed directly, and every index is provably inside
/// them: a code is read at most twelve bits wide, so it is below
/// [`MAX_CODES`]; `next` is only ever stored to while it is below
/// [`MAX_CODES`]; and a string is walked for exactly the `length` its own
/// entry was built with, through prefixes that were themselves codes.
fn lzw(data: &[u8], min: u8, out: &mut [u8], w: &mut Warnings) -> usize {
    let clear = 1usize << min;
    let end = clear + 1;
    let mut prefix = vec![0u16; MAX_CODES];
    let mut suffix = vec![0u8; MAX_CODES];
    let mut first = vec![0u8; MAX_CODES];
    let mut length = vec![0u16; MAX_CODES];
    for code in 0..clear.min(MAX_CODES) {
        // A root is one index; `min` is at most 8, so `code` fits a byte.
        suffix[code] = code as u8;
        first[code] = code as u8;
        length[code] = 1;
    }

    let mut width = u32::from(min) + 1;
    let mut next = clear + 2;
    let mut previous: Option<usize> = None;
    let mut written = 0usize;
    let mut bitpos = 0u64;
    let total_bits = (data.len() as u64) * 8;

    while written < out.len() {
        w.step_by(1);
        if bitpos + u64::from(width) > total_bits {
            break;
        }
        let code = read_lsb(data, bitpos, width);
        bitpos += u64::from(width);

        if code == clear {
            width = u32::from(min) + 1;
            next = clear + 2;
            previous = None;
            continue;
        }
        if code == end {
            break;
        }
        match previous {
            None => {
                // The first code after a clear must be a root.
                if code >= clear {
                    w.push(Warning::BadLzwCode);
                    break;
                }
            }
            Some(p) => {
                let head = if code < next {
                    first[code]
                } else if code == next {
                    // Appendix F's KwKwK case: the code being defined now.
                    first[p]
                } else {
                    w.push(Warning::BadLzwCode);
                    break;
                };
                if next < MAX_CODES {
                    prefix[next] = p as u16;
                    suffix[next] = head;
                    first[next] = first[p];
                    length[next] = length[p].saturating_add(1);
                    next += 1;
                }
            }
        }

        // Written back to front, since the table stores a string as its last
        // index and the code of everything before it.
        let len = usize::from(length[code]);
        let mut c = code;
        for k in (0..len).rev() {
            if let Some(slot) = out.get_mut(written + k) {
                *slot = suffix[c];
            }
            c = usize::from(prefix[c]);
        }
        written = written.saturating_add(len);
        previous = Some(code);

        // Appendix F: the width grows when the next code would not fit.
        if next == 1usize << width && width < 12 {
            width += 1;
        }
    }
    written.min(out.len())
}

/// `width` bits at `bitpos`, least significant first — GIF's packing.
fn read_lsb(data: &[u8], bitpos: u64, width: u32) -> usize {
    let byte = (bitpos / 8) as usize;
    let off = (bitpos % 8) as u32;
    let b0 = u32::from(data.get(byte).copied().unwrap_or(0));
    let b1 = u32::from(data.get(byte + 1).copied().unwrap_or(0));
    let b2 = u32::from(data.get(byte + 2).copied().unwrap_or(0));
    // width <= 12 and off <= 7, so a code never spans more than three bytes.
    let chunk = b0 | (b1 << 8) | (b2 << 16);
    ((chunk >> off) & ((1u32 << width) - 1)) as usize
}

#[cfg(test)]
mod tests;
