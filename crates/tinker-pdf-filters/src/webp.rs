//! WebP — RFC 9649 — as a *container* decoder.
//!
//! No PDF stream is ever a WebP file, so this is not a `/Filter`. It is here
//! for `gif.rs`'s reason: the tier-4 archive row names WebP as a format a
//! comic page arrived in and became a placeholder for, and EPUB 3.3 §3.2 makes
//! it a core media type an `<img>` may name.
//!
//! # What is read
//!
//! RFC 9649 §2's RIFF container in all three layouts — simple lossy (`VP8 `),
//! simple lossless (`VP8L`), and extended (`VP8X`) with its `ALPH`, `ANIM`
//! and `ANMF` chunks — §3's lossless bitstream, in `webp/vp8l.rs`, and the
//! lossy one, RFC 6386's VP8 key frame, in `webp/vp8.rs`, with the `ALPH`
//! chunk beside it.
//!
//! # The decisions a WebP forces, each taken once
//!
//! - **The first frame of an animation is the picture**, to [`webp_decode`], for
//!   `gif.rs`'s reason, with [`Warning::WebpFramesIgnored`] when there are
//!   more. It is placed at its own offset on the `VP8X` canvas, and the canvas
//!   around it is transparent: §2.7.1.1 makes the `ANIM` background colour "a
//!   hint" that viewers "are not required to use", and a hint is not a picture.
//! - **[`webp_frames`] has every one of them**, as the canvas is with it: the
//!   rectangle of the frame before it cleared, where that frame's disposal
//!   method says so, to the same transparent background, and its own pixels
//!   over what that left or in its place, by its blending method. Blending is
//!   done "in linear color space" as §2.7.1.1 says it should be, a profile in
//!   the file being read no more than it is for a still picture: sRGB, which is
//!   what the section assumes without one.
//! - **An image whose every alpha is 255 comes back RGB**, not RGBA. VP8L
//!   carries an alpha channel always and its `alpha_is_used` bit "SHOULD NOT
//!   impact decoding" (§3.4), so opacity is read from the samples rather than
//!   the flag — and an opaque picture needs no soft mask.
//! - **A lossy picture is converted the way libwebp converts one.** RFC 6386
//!   ends at the Y, U and V planes; how they become RGB is a choice, and the
//!   choice taken is the one every browser's WebP decoder makes: libwebp's
//!   "fancy" chroma upsampling and its fixed-point BT.601 conversion, both
//!   integer arithmetic, in `vp8::to_argb`. The choice is libwebp's; the
//!   evidence is not. `vp8/tests.rs` holds the planes to the WebM project's
//!   published test vectors and the conversion to BT.601's matrix and the
//!   upsampler's 9:3:3:1 weights, and no test takes libwebp's output as an
//!   answer (ruling 13).
//! - **An `ALPH` chunk that will not decode leaves the picture opaque**, with
//!   [`Warning::WebpAlphaDropped`]: the colour is intact and is still the
//!   picture, which is ruling 2's trade. libwebp refuses the whole file.
//! - **Damage inside the pixel data leaves a partial image**, with
//!   [`Warning::TruncatedInput`] or [`Warning::WebpCorruptData`]: the rest of
//!   a lossless picture is transparent black, which is what an ARGB word of
//!   zero is, and the macroblocks a lossy one never reached are opaque black.
//!   Damage in anything that says how to read the pixels (a header, a
//!   transform, a prefix code) is a [`WebpError`], because nothing after it
//!   can be read.

use crate::animation::{Canvas, Light, Spent};
use crate::raster::ImagePixels;
use crate::{Limits, Warning, Warnings, MAX_ANIMATION_SAMPLES};

mod vp8;
pub(crate) mod vp8l;

// --- the budget ---------------------------------------------------------

/// Samples in the **output** raster — `width x height x 4`, the RGBA every
/// WebP decodes to before an opaque one is narrowed — checked with a saturating
/// multiply before any buffer exists.
///
/// | | Samples |
/// | --- | --- |
/// | The most any fixture in this crate spends | 61 440 — Pillow's mixed 160 x 96 |
/// | A comic page: 2000 x 3000 | 24 000 000 |
/// | **This cap** | **67 108 864** |
///
/// `MAX_PNG_SAMPLES`'s `1 << 26`, for its arithmetic. A VP8L or VP8 header's
/// 14-bit dimensions can ask for 16 384 x 16 384 x 4 — 2^30 samples from five
/// bytes — and a `VP8X` canvas's 24-bit ones for 2^50, so the cap is what
/// stands between any of them and an allocation. The decoders' working
/// buffers are one `u32` a pixel, the same bytes, and a lossy frame's planes
/// half as much again over its macroblock grid.
///
/// **Reachable**: `an_image_past_the_sample_cap_is_refused_before_it_allocates`
/// builds both headers.
pub const MAX_WEBP_SAMPLES: u64 = 1 << 26;

// --- the refusals -------------------------------------------------------

/// Why a WebP was refused outright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebpError {
    /// Not `RIFF` .... `WEBP`.
    NotWebp,
    /// A chunk, a header or a prefix code is cut off before it ends.
    Truncated,
    /// The container holds no `VP8 `, `VP8L` or `ANMF` chunk to decode.
    NoImage,
    /// A lossless bitstream that breaks a rule of RFC 9649 §3, named.
    Lossless(&'static str),
    /// A lossy bitstream that breaks a rule of RFC 6386, or is a frame a
    /// still image is not (an inter frame, a hidden one), named.
    Lossy(&'static str),
    /// A zero dimension in a VP8 header (the other headers store a
    /// dimension less one, and cannot say zero).
    BadDimensions { width: u32, height: u32 },
    /// [`MAX_WEBP_SAMPLES`] would be spent, or [`MAX_ANIMATION_SAMPLES`] by the
    /// frames so far and one more. Refused before any buffer exists.
    TooManySamples { samples: u64, max: u64 },
    /// The raster would be larger than the caller's own
    /// [`Limits::max_output`].
    ExceedsOutputLimit { bytes: u64, limit: usize },
}

impl core::fmt::Display for WebpError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotWebp => f.write_str("not a WebP: no RIFF/WEBP header"),
            Self::Truncated => f.write_str("the WebP is cut off"),
            Self::NoImage => f.write_str("a WebP with no image chunk"),
            Self::Lossless(why) => write!(f, "WebP lossless bitstream: {why}"),
            Self::Lossy(why) => write!(f, "WebP lossy bitstream: {why}"),
            Self::BadDimensions { width, height } => {
                write!(f, "WebP dimensions {width} x {height}")
            }
            Self::TooManySamples { samples, max } => {
                write!(f, "{samples} samples, ceiling is {max}")
            }
            Self::ExceedsOutputLimit { bytes, limit } => {
                write!(f, "{bytes} bytes of raster, caller's ceiling is {limit}")
            }
        }
    }
}

impl std::error::Error for WebpError {}

// --- what comes out -----------------------------------------------------

/// A decoded WebP: its picture, the first frame of an animation, or the canvas
/// as it is with one of the later ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebpImage {
    pub width: u32,
    pub height: u32,
    /// RGB when every sample is opaque, RGBA otherwise; never indexed.
    pub pixels: ImagePixels,
    /// False when the pixel data ended or broke before the image did, and for a
    /// frame of [`webp_frames`] when that of any that is still to be seen did.
    pub complete: bool,
    /// Typed leniency records (ruling 10), deduplicated.
    pub warnings: Vec<Warning>,
}

/// One RIFF chunk: its FourCC and its payload.
#[derive(Clone, Copy)]
struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

/// §2.3: chunks end to end, each padded to an even length.
fn chunks<'a>(mut body: &'a [u8], w: &mut Warnings) -> Vec<Chunk<'a>> {
    let mut out = Vec::new();
    while body.len() >= 8 {
        let kind = [body[0], body[1], body[2], body[3]];
        let size = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
        let rest = &body[8..];
        let data = match rest.get(..size) {
            Some(d) => d,
            None => {
                // A chunk that says it is longer than the file: the bytes that
                // are there, and a record that they were not all there.
                w.push(Warning::TruncatedInput);
                rest
            }
        };
        out.push(Chunk { kind, data });
        let step = size.saturating_add(size & 1);
        body = rest.get(step..).unwrap_or(&[]);
    }
    out
}

fn u24(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(u32::from(s[0]) | (u32::from(s[1]) << 8) | (u32::from(s[2]) << 16))
}

/// The cap and the caller's ceiling, charged on a picture about to be made.
fn charge(width: u64, height: u64, limits: &Limits) -> Result<(), WebpError> {
    let samples = width.saturating_mul(height).saturating_mul(4);
    if samples > MAX_WEBP_SAMPLES {
        return Err(WebpError::TooManySamples {
            samples,
            max: MAX_WEBP_SAMPLES,
        });
    }
    if samples > limits.max_output as u64 {
        return Err(WebpError::ExceedsOutputLimit {
            bytes: samples,
            limit: limits.max_output,
        });
    }
    Ok(())
}

/// A decoded frame: ARGB words, row-major.
struct Frame {
    width: usize,
    height: usize,
    argb: Vec<u32>,
    complete: bool,
}

// --- the entry point ----------------------------------------------------

/// The container, the first frame's bitstream, its alpha, and the canvas.
///
/// # Errors
/// Any [`WebpError`].
pub fn webp_decode(bytes: &[u8], limits: &Limits) -> Result<WebpImage, WebpError> {
    webp_decode_counted(bytes, limits).0
}

/// [`webp_decode`], and the steps it took (`docs/design/resource-exhaustion.md`,
/// "The counters"): for a lossless frame, each entry of each prefix code's
/// alphabet built, each code length read, each literal, copy or cache hit
/// decoded and each pixel a copy wrote, and each pixel every transform
/// undid; for a lossy one, each boolean every partition decoded, each sample
/// of each macroblock predicted and rebuilt, and each sample the loop filter
/// passed over; and each byte of the picture returned.
pub fn webp_decode_counted(bytes: &[u8], limits: &Limits) -> (Result<WebpImage, WebpError>, u64) {
    let mut steps = 0u64;
    let image = decode_with(bytes, limits, &mut steps);
    (image, steps)
}

/// Every frame of an animated WebP, as the canvas is with it: composited on the
/// ones before it by RFC 9649 §2.7's rules, one at a time and in the file's
/// order. A file that is no animation has none.
///
/// Of a whole file the first is the picture that [`webp_decode`] gives. A frame
/// that cannot be decoded is its [`WebpError`], and the ones after it go on
/// without it; past [`MAX_ANIMATION_SAMPLES`] the error is
/// [`WebpError::TooManySamples`] with that bound, and nothing comes after it.
///
/// # Errors
/// [`WebpError::NotWebp`], [`WebpError::Truncated`] for a canvas whose size is
/// cut short, and those of one that is too large.
pub fn webp_frames<'a>(bytes: &'a [u8], limits: &Limits) -> Result<WebpFrames<'a>, WebpError> {
    let list = container(bytes, &mut Warnings::default())?;
    let (mut frames, mut size) = (Vec::new(), (0, 0));
    if let Some((first, rest)) = list.split_first().filter(|(c, _)| &c.kind == b"VP8X") {
        frames = frames_of(rest).map(|chunk| chunk.data).collect();
        let (width, height) = canvas_of(first.data)?;
        if !frames.is_empty() {
            charge(width, height, limits)?;
            size = (width as usize, height as usize);
        }
    }
    Ok(WebpFrames {
        frames: frames.into_iter(),
        canvas: Canvas::new(size.0, size.1, [0; 4]),
        limits: *limits,
        spent: Spent::default(),
        light: Light::new(),
    })
}

/// How many frames a WebP's animation has, whether or not any of them can be
/// decoded: what [`webp_frames`] goes through. Nought for a still picture and
/// for what is no WebP.
#[must_use]
pub fn webp_frame_count(bytes: &[u8]) -> usize {
    match container(bytes, &mut Warnings::default()).as_deref() {
        Ok([first, rest @ ..]) if &first.kind == b"VP8X" => frames_of(rest).count(),
        _ => 0,
    }
}

/// The frames of a WebP's animation, each composited on the ones before it
/// ([`webp_frames`]).
pub struct WebpFrames<'a> {
    /// What is left of the `ANMF` chunks.
    frames: std::vec::IntoIter<&'a [u8]>,
    canvas: Canvas,
    limits: Limits,
    spent: Spent,
    light: Light,
}

impl Iterator for WebpFrames<'_> {
    type Item = Result<WebpImage, WebpError>;

    fn next(&mut self) -> Option<Self::Item> {
        let chunk = self.frames.next()?;
        let drawn = self.draw(chunk);
        if let Err(WebpError::TooManySamples { max, .. }) = drawn {
            if max == MAX_ANIMATION_SAMPLES {
                self.frames = Vec::new().into_iter();
            }
        }
        Some(drawn)
    }
}

impl WebpFrames<'_> {
    /// One `ANMF` chunk (§2.7.1.1), drawn.
    fn draw(&mut self, anmf: &[u8]) -> Result<WebpImage, WebpError> {
        let canvas = &mut self.canvas;
        canvas.dispose();
        // What is refused from here on is not drawn, and is missed.
        canvas.drawn(canvas.rect((0, 0), (0, 0)), false, false);
        let field = |at| Ok(u24(anmf, at).ok_or(WebpError::Truncated)? as usize);
        let (x, y) = (2 * field(0)?, 2 * field(3)?);
        let rect = canvas.rect((x, y), (field(6)? + 1, field(9)? + 1));
        // After twenty-four bits of the frame's duration: six reserved, the
        // blending method, and the disposal method.
        let methods = *anmf.get(15).ok_or(WebpError::Truncated)?;
        let (overwrites, clears) = (methods & 0x02 != 0, methods & 0x01 != 0);
        if clears {
            canvas.fill_after(rect, [0; 4]);
        }

        let mut w = Warnings::default();
        let inner = chunks(anmf.get(16..).unwrap_or(&[]), &mut w);
        let (alpha, bitstream) = frame_chunks(&inner)?;
        let (width, height) = canvas.size();
        let (limits, spent) = (&self.limits, &mut self.spent);
        let check = |own_width: usize, own_height: usize| {
            let (own_width, own_height) = (own_width as u64, own_height as u64);
            charge(own_width, own_height, limits)?;
            let own = own_width.saturating_mul(own_height);
            let samples = spent.frame((width as u64).saturating_mul(height as u64), own);
            samples.map_err(|samples| WebpError::TooManySamples {
                samples,
                max: MAX_ANIMATION_SAMPLES,
            })
        };
        let frame = decode_frame(alpha, bitstream, check, &mut w)?;

        let mut covering = canvas.rect((x, y), (frame.width, frame.height)) == rect;
        for (at, argb) in frame.argb.iter().enumerate() {
            let Some(pixel) = canvas.pixel(x + at % frame.width, y + at / frame.width) else {
                continue;
            };
            let [a, r, g, b] = argb.to_be_bytes();
            *pixel = match overwrites {
                true => [r, g, b, a],
                false => over([r, g, b, a], *pixel, &self.light),
            };
            covering &= overwrites || a == 255;
        }
        canvas.drawn(rect, frame.complete, covering);
        Ok(WebpImage {
            width: width as u32,
            height: height as u32,
            pixels: canvas.picture(),
            complete: canvas.whole(),
            warnings: w.into_vec(),
        })
    }
}

/// §2.7.1.1's blend of one pixel over another, neither of them premultiplied:
///
/// ```text
/// blend.A = src.A + dst.A * (1 - src.A / 255)
/// blend.RGB = (src.RGB * src.A + dst.RGB * dst.A * (1 - src.A / 255)) / blend.A
/// ```
///
/// with the colours in light, and nought for one that is nowhere.
fn over(src: [u8; 4], dst: [u8; 4], light: &Light) -> [u8; 4] {
    match (src[3], dst[3]) {
        (255, _) => return src,
        (0, _) => return dst,
        (_, 0) => return src,
        _ => {}
    }
    // Both weights, and their sum, are 255 times what the formula has.
    let above = u32::from(src[3]) * 255;
    let below = u32::from(dst[3]) * (255 - u32::from(src[3]));
    let sum = above + below;
    let mixed = |c: usize| {
        let light_of = light.of(src[c]) * f64::from(above) + light.of(dst[c]) * f64::from(below);
        light.byte(light_of / f64::from(sum))
    };
    [mixed(0), mixed(1), mixed(2), ((sum + 127) / 255) as u8]
}

/// §2.3's RIFF file header, and the chunks after it.
fn container<'a>(bytes: &'a [u8], w: &mut Warnings) -> Result<Vec<Chunk<'a>>, WebpError> {
    if !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice())) {
        return Err(WebpError::NotWebp);
    }
    let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    // §2.3: the RIFF size counts from after itself, so the file is it plus 8.
    let end = declared.saturating_add(8).min(bytes.len());
    if declared.saturating_add(8) > bytes.len() {
        w.push(Warning::TruncatedInput);
    }
    let body = bytes.get(12..end).unwrap_or(&[]);
    Ok(chunks(body, w))
}

fn decode_with(bytes: &[u8], limits: &Limits, steps: &mut u64) -> Result<WebpImage, WebpError> {
    let mut w = Warnings::default();
    let list = container(bytes, &mut w)?;
    let first = list.first().ok_or(WebpError::NoImage)?;

    let Frame {
        width,
        height,
        argb,
        complete,
    } = match &first.kind {
        b"VP8L" | b"VP8 " => decode_frame(None, *first, within(limits), &mut w)?,
        b"VP8X" => extended(first.data, &list[1..], limits, &mut w)?,
        _ => return Err(WebpError::NoImage),
    };

    let opaque = argb.iter().all(|&p| p >> 24 == 0xff);
    let pixels = if opaque {
        ImagePixels::Rgb(
            argb.iter()
                .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                .collect(),
        )
    } else {
        ImagePixels::Rgba(
            argb.iter()
                .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                .collect(),
        )
    };
    w.step_len(pixels.data().len());
    *steps = w.steps();
    Ok(WebpImage {
        width: width as u32,
        height: height as u32,
        pixels,
        complete,
        warnings: w.into_vec(),
    })
}

/// §2.7: a `VP8X` file — a still image with its optional `ALPH`, or an
/// animation whose first `ANMF` frame is drawn on the canvas.
fn extended(
    header: &[u8],
    rest: &[Chunk<'_>],
    limits: &Limits,
    w: &mut Warnings,
) -> Result<Frame, WebpError> {
    let (canvas_w, canvas_h) = canvas_of(header)?;

    let frames: Vec<&Chunk<'_>> = frames_of(rest).collect();
    if let Some(anmf) = frames.first() {
        if frames.len() > 1 {
            w.push(Warning::WebpFramesIgnored);
        }
        charge(canvas_w, canvas_h, limits)?;
        let (cw, ch) = (canvas_w as usize, canvas_h as usize);
        let d = anmf.data;
        let x = u24(d, 0).ok_or(WebpError::Truncated)? as usize * 2;
        let y = u24(d, 3).ok_or(WebpError::Truncated)? as usize * 2;
        let inner = chunks(d.get(16..).unwrap_or(&[]), w);
        let (alpha, bitstream) = frame_chunks(&inner)?;
        let frame = decode_frame(alpha, bitstream, within(limits), w)?;
        // §2.7.2: the first frame over a cleared canvas — which blending or
        // not leaves as the frame's own pixels — clipped to the canvas.
        let mut canvas = vec![0u32; cw * ch];
        for fy in 0..frame.height {
            for fx in 0..frame.width {
                let (cx, cy) = (x + fx, y + fy);
                if cx < cw && cy < ch {
                    if let (Some(slot), Some(&p)) = (
                        canvas.get_mut(cy * cw + cx),
                        frame.argb.get(fy * frame.width + fx),
                    ) {
                        *slot = p;
                    }
                }
            }
        }
        return Ok(Frame {
            width: cw,
            height: ch,
            argb: canvas,
            complete: frame.complete,
        });
    }
    let (alpha, bitstream) = frame_chunks(rest)?;
    decode_frame(alpha, bitstream, within(limits), w)
}

/// §2.7's canvas: the two 24-bit fields of a `VP8X` header, each less one.
fn canvas_of(header: &[u8]) -> Result<(u64, u64), WebpError> {
    let field = |at| Ok(u64::from(u24(header, at).ok_or(WebpError::Truncated)?) + 1);
    Ok((field(4)?, field(7)?))
}

/// The frames of an animation, among the chunks after the `VP8X` one.
fn frames_of<'c, 'a>(rest: &'c [Chunk<'a>]) -> impl Iterator<Item = &'c Chunk<'a>> {
    rest.iter().filter(|chunk| &chunk.kind == b"ANMF")
}

/// [`charge`], of a picture whose size its own bitstream has.
fn within(limits: &Limits) -> impl Fn(usize, usize) -> Result<(), WebpError> + '_ {
    |width, height| charge(width as u64, height as u64, limits)
}

/// The optional `ALPH` chunk and the bitstream chunk of one frame.
fn frame_chunks<'a>(list: &[Chunk<'a>]) -> Result<(Option<&'a [u8]>, Chunk<'a>), WebpError> {
    let alpha = list.iter().find(|c| &c.kind == b"ALPH").map(|c| c.data);
    let bitstream = list
        .iter()
        .find(|c| &c.kind == b"VP8 " || &c.kind == b"VP8L")
        .copied()
        .ok_or(WebpError::NoImage)?;
    Ok((alpha, bitstream))
}

/// One frame's bitstream, and its `ALPH` when it is lossy. `check` charges the
/// picture before any buffer exists.
fn decode_frame(
    alpha: Option<&[u8]>,
    bitstream: Chunk<'_>,
    check: impl FnOnce(usize, usize) -> Result<(), WebpError>,
    w: &mut Warnings,
) -> Result<Frame, WebpError> {
    if &bitstream.kind == b"VP8L" {
        // §2.7.1.2: "A frame containing a 'VP8L' Chunk SHOULD NOT contain"
        // an `ALPH` — its alpha is its own — so one that does is ignored.
        let (width, height, argb, complete) = vp8l::decode(bitstream.data, w, check)?;
        return Ok(Frame {
            width,
            height,
            argb,
            complete,
        });
    }
    let picture = vp8::decode(bitstream.data, w, check)?;
    let plane = alpha.and_then(|data| {
        let plane = alpha_plane(data, picture.width, picture.height, w);
        if plane.is_none() {
            w.push(Warning::WebpAlphaDropped);
        }
        plane
    });
    Ok(Frame {
        width: picture.width,
        height: picture.height,
        argb: vp8::to_argb(&picture, plane.as_deref()),
        complete: picture.complete,
    })
}

/// §2.7.1.2: an `ALPH` chunk's alpha plane, `width x height` bytes.
///
/// `None` when it will not decode — a compression or pre-processing method
/// past those §2.7.1.2 defines, reserved bits set, a raw plane that is short,
/// or a lossless stream refused — which the caller turns into an opaque
/// picture and [`Warning::WebpAlphaDropped`]. libwebp refuses the same
/// headers.
fn alpha_plane(data: &[u8], width: usize, height: usize, w: &mut Warnings) -> Option<Vec<u8>> {
    let header = *data.first()?;
    let compression = header & 0x03;
    let filtering = (header >> 2) & 0x03;
    let preprocessing = (header >> 4) & 0x03;
    // Pre-processing 1 says the encoder reduced the levels; it changes
    // nothing a decoder does, but a value past it is not one §2.7.1.2 has.
    if preprocessing > 1 || header >> 6 != 0 {
        return None;
    }
    let stream = data.get(1..)?;
    let mut plane = match compression {
        0 => {
            let raw = stream.get(..width * height)?;
            raw.to_vec()
        }
        1 => {
            let mut inner = Warnings::default();
            let (argb, complete) = vp8l::image_stream(stream, width, height, &mut inner).ok()?;
            // The plane's leniencies are its own, and its work is the
            // picture's.
            w.step_by(inner.steps());
            if !complete {
                w.push(Warning::TruncatedInput);
            }
            // The alpha values are the green channel (§2.7.1.2).
            argb.iter().map(|&p| (p >> 8) as u8).collect()
        }
        _ => return None,
    };
    unfilter(&mut plane, width, height, filtering);
    w.step_len(plane.len());
    Some(plane)
}

/// §2.7.1.2's three alpha filters, undone in place.
fn unfilter(plane: &mut [u8], width: usize, height: usize, method: u8) {
    if method == 0 {
        return;
    }
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let predictor = if x == 0 && y == 0 {
                0
            } else if y == 0 {
                // The top row is predicted from the left, whatever the method.
                i32::from(plane[i - 1])
            } else if x == 0 {
                // The left column from above, whatever the method.
                i32::from(plane[i - width])
            } else {
                let (a, b, c) = (
                    i32::from(plane[i - 1]),
                    i32::from(plane[i - width]),
                    i32::from(plane[i - width - 1]),
                );
                match method {
                    1 => a,
                    2 => b,
                    _ => (a + b - c).clamp(0, 255),
                }
            };
            if let Some(v) = plane.get_mut(i) {
                *v = (i32::from(*v) + predictor) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests;
