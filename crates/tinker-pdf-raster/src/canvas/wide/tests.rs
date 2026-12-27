//! RC-07.3's exit (`docs/design/sixteen-bit.md`, milestone 2): a 16-bit
//! canvas's top bytes are the 8-bit canvas's bytes after the same
//! operations, over the domain RC-07.2's census swept and over every
//! operation and format; its low bytes are the design's closed forms,
//! computed here from the design's table rather than borrowed from the
//! module; and it extracts to every format.
//!
//! Today's byte comes from an 8-bit `Canvas` itself, never from a formula
//! written here, and the 16-bit values the closed-form test expects from
//! arithmetic written here.

use super::{widen, Color16, WideSpotColour};
use crate::blend::BlendMode;
use crate::canvas::{
    Canvas, Channels, Color, MaskKind, PixelFormat, PlateInk, SpotColour, Spots, Unmarked,
};
use crate::Mask;

// ---- the design's table, written here -------------------------------------

/// `widen(b)`: `257·b`.
fn widened(byte: u8) -> u32 {
    257 * u32::from(byte)
}

/// `hold(S, v)`: `S` clamped into `256·v ..= 256·v + 255`.
fn held(value: u32, byte: u8) -> u32 {
    value.clamp(256 * u32::from(byte), 256 * u32::from(byte) + 255)
}

/// `mul16(a, b)`: `(a·b + 32 767) / 65 535`.
fn times16(a: u32, b: u32) -> u32 {
    ((u64::from(a) * u64::from(b) + 32_767) / 65_535) as u32
}

/// `round(65 535·x)`.
fn sixteen(x: f64) -> u32 {
    (x * 65_535.0).round() as u32
}

// ---- helpers ------------------------------------------------------------

/// A mask over the `width` by `height` pixels at the origin, each pixel's
/// coverage `cover(x, y)`.
fn mask_of(width: u32, height: u32, cover: impl Fn(u32, u32) -> u8) -> Mask {
    Mask {
        x0: 0,
        y0: 0,
        width,
        height,
        data: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| cover(x, y))
            .collect(),
        outside: 0,
    }
}

/// Sample `i` of pixel `(x, y)` of a 16-bit canvas.
fn sample_of(canvas: &Canvas, x: u32, y: u32, i: usize) -> u32 {
    let at = y as usize * canvas.stride + x as usize * canvas.format.pixel_bytes() + 2 * i;
    u32::from(u16::from_be_bytes([canvas.data[at], canvas.data[at + 1]]))
}

/// Asserts the 16-bit canvas's top bytes are the 8-bit canvas's bytes,
/// naming the first that is not.
#[track_caller]
fn tops_are(wide: &Canvas, narrow: &Canvas, what: &str) {
    assert!(
        wide.format.is_wide(),
        "{what}: {:?} is not 16-bit",
        wide.format
    );
    assert_eq!(wide.format.narrow(), narrow.format, "{what}");
    assert_eq!(
        (wide.width, wide.height, wide.origin()),
        (narrow.width, narrow.height, narrow.origin()),
        "{what}"
    );
    let tops = wide.narrowed();
    if let Some(at) = tops.data.iter().zip(&narrow.data).position(|(a, b)| a != b) {
        let pixel = at / narrow.format.components();
        panic!(
            "{what}: byte {at} (pixel ({}, {}), component {}) tops out at {} where the 8-bit \
             canvas holds {}",
            pixel % narrow.width as usize,
            pixel / narrow.width as usize,
            at % narrow.format.components(),
            tops.data[at],
            narrow.data[at],
        );
    }
    assert_eq!(tops.data.len(), narrow.data.len(), "{what}");
}

/// Every 8-bit format, plates with no spot and with two among them.
fn formats() -> Vec<PixelFormat> {
    let plates = |count| PixelFormat::Plates {
        spots: Spots::new(count).expect("under the cap"),
    };
    vec![
        PixelFormat::Gray8,
        PixelFormat::GrayA8,
        PixelFormat::Rgb8,
        PixelFormat::Rgba8,
        PixelFormat::CmykA8,
        PixelFormat::LabA8,
        PixelFormat::Bgr8,
        PixelFormat::Bgra8,
        plates(0),
        plates(2),
    ]
}

/// The format a group's buffer opens in over a canvas of `format`: the same
/// colours, carrying alpha.
fn with_alpha(format: PixelFormat) -> PixelFormat {
    match format.narrow() {
        PixelFormat::Gray8 => PixelFormat::GrayA8,
        PixelFormat::Rgb8 => PixelFormat::Rgba8,
        PixelFormat::Bgr8 => PixelFormat::Bgra8,
        other => other,
    }
}

// ---- the exit tests --------------------------------------------------------

/// **A 16-bit composite tops out at the 8-bit composite** over the domain
/// RC-07.2's census swept, each 8-bit operand widened: the effective alpha
/// — every coverage against every constant alpha, and alphas between the
/// levels — over an opaque black backdrop; the opaque branch — every
/// effective alpha, source and backdrop; and the straight-alpha branch —
/// every effective alpha against every backdrop alpha short of opaque, on a
/// grid of sources and backdrops a seventeenth apart.
#[test]
fn a_sixteen_bit_composite_tops_out_at_the_eight_bit_composite() {
    let ramp = mask_of(256, 1, |x, _| x as u8);
    let alphas = (0..=255u32).map(|level| f64::from(level) / 255.0).chain([
        0.1981,
        0.37,
        1.0 / 3.0,
        0.5,
        0.999,
        0.001,
    ]);
    for alpha in alphas {
        let mut narrow = Canvas::new(256, 1, PixelFormat::Gray8, Color::BLACK);
        let mut wide = Canvas::new(256, 1, PixelFormat::Gray16, Color::BLACK);
        narrow.fill_mask(&ramp, Color::WHITE, alpha);
        wide.fill_mask(&ramp, Color::WHITE, alpha);
        tops_are(&wide, &narrow, &format!("the effective alpha at {alpha}"));
    }

    let coverage = mask_of(256, 256, |x, _| x as u8);
    let mut backdrop = Canvas::new(256, 256, PixelFormat::Rgb8, Color::BLACK);
    for y in 0..256usize {
        for x in 0..256usize {
            let at = y * backdrop.stride + x * 3;
            let v = y as u8;
            backdrop.data[at..at + 3].copy_from_slice(&[v, 255 - v, v.wrapping_mul(7)]);
        }
    }
    let wide_backdrop = backdrop.widened();
    for s in 0..=255u8 {
        let colour = Color::rgb(s, 255 - s, s.wrapping_mul(13));
        let mut narrow = backdrop.clone();
        let mut wide = wide_backdrop.clone();
        narrow.fill_mask(&coverage, colour, 1.0);
        wide.fill_mask(&coverage, colour, 1.0);
        tops_are(
            &wide,
            &narrow,
            &format!("the opaque branch under source {s}"),
        );
    }

    let coverage = mask_of(256, 255, |x, _| x as u8);
    let grid = |i: u32| (17 * (i % 16)) as u8;
    for group in 0..6u32 {
        let mut backdrop = Canvas::new(256, 255, PixelFormat::Rgba8, Color::TRANSPARENT);
        for y in 0..255usize {
            for x in 0..256usize {
                let at = y * backdrop.stride + x * 4;
                backdrop.data[at..at + 4].copy_from_slice(&[
                    grid(3 * group),
                    grid(3 * group + 1),
                    grid(3 * group + 2),
                    y as u8,
                ]);
            }
        }
        let wide_backdrop = backdrop.widened();
        for s in 0..16u32 {
            let colour = Color::rgb(grid(s), grid(s + 5), grid(s + 11));
            let mut narrow = backdrop.clone();
            let mut wide = wide_backdrop.clone();
            narrow.fill_mask(&coverage, colour, 1.0);
            wide.fill_mask(&coverage, colour, 1.0);
            tops_are(
                &wide,
                &narrow,
                &format!("the straight-alpha branch, backdrops {group}, source {s}"),
            );
        }
    }
}

/// **A 16-bit sample's low byte is the design's closed form**, computed here
/// from its table: a half-alpha fill, a half-covered edge, an alpha whose
/// 16-bit rounding falls outside today's interval and is held at its end,
/// a half-alpha fill onto nothing, and a fill at a fractional alpha and
/// coverage over a half-transparent backdrop through the straight-alpha
/// branch, its alpha channel beside it — each over the byte an 8-bit
/// canvas holds after the same fill.
#[test]
fn a_sixteen_bit_low_byte_is_the_design_s_closed_form() {
    let full = mask_of(1, 1, |_, _| 255);

    // White over opaque black at alpha one half: `q16(0.5)` is held to
    // today's level 128, and the opaque branch is `mul16(65 535, a)`.
    let today = {
        let mut narrow = Canvas::new(1, 1, PixelFormat::Gray8, Color::BLACK);
        narrow.fill_mask(&full, Color::WHITE, 0.5);
        narrow.data[0]
    };
    let a = held(sixteen(0.5), 128);
    let expected = held(times16(65_535, a) + times16(0, 65_535 - a), today);
    let mut wide = Canvas::new(1, 1, PixelFormat::Gray16, Color::BLACK);
    wide.fill_mask(&full, Color::WHITE, 0.5);
    assert_eq!(sample_of(&wide, 0, 0, 0), expected, "a half-alpha fill");
    assert_eq!(expected, 32_768, "a half-alpha fill, worked by hand");

    // A half-covered edge: coverage 128 enters widened, `257·128`.
    let edge = mask_of(1, 1, |_, _| 128);
    let today = {
        let mut narrow = Canvas::new(1, 1, PixelFormat::Gray8, Color::BLACK);
        narrow.fill_mask(&edge, Color::WHITE, 1.0);
        narrow.data[0]
    };
    let a = held(times16(times16(widened(128), 65_535), 65_535), today);
    let mut wide = Canvas::new(1, 1, PixelFormat::Gray16, Color::BLACK);
    wide.fill_mask(&edge, Color::WHITE, 1.0);
    assert_eq!(
        sample_of(&wide, 0, 0, 0),
        held(times16(65_535, a), today),
        "a half-covered edge"
    );
    assert_eq!(
        sample_of(&wide, 0, 0, 0),
        widened(128),
        "a half-covered edge, by hand"
    );

    // 0.1981 is 51 at eight bits and 12 983 at sixteen, whose top byte is
    // 50: held at the interval's foot, 256·51.
    let mut narrow = Canvas::new(1, 1, PixelFormat::Gray8, Color::BLACK);
    narrow.fill_mask(&full, Color::WHITE, 0.1981);
    let mut wide = Canvas::new(1, 1, PixelFormat::Gray16, Color::BLACK);
    wide.fill_mask(&full, Color::WHITE, 0.1981);
    assert_eq!(narrow.data[0], 51);
    assert_eq!(
        sixteen(0.1981) >> 8,
        50,
        "the 16-bit rounding is a level below"
    );
    let a = held(sixteen(0.1981), 51);
    assert_eq!(a, 256 * 51);
    assert_eq!(sample_of(&wide, 0, 0, 0), held(times16(65_535, a), 51));

    // A half-alpha fill onto nothing: the straight-alpha branch over a
    // backdrop alpha of zero divides the colour back out to the source's.
    let mut narrow = Canvas::new(1, 1, PixelFormat::Rgba8, Color::TRANSPARENT);
    narrow.fill_mask(&full, Color::rgb(200, 100, 50), 0.5);
    let mut wide = Canvas::new(1, 1, PixelFormat::Rgba16, Color::TRANSPARENT);
    wide.fill_mask(&full, Color::rgb(200, 100, 50), 0.5);
    let a = held(sixteen(0.5), 128);
    for (i, source) in [200u8, 100, 50].into_iter().enumerate() {
        let cs = widened(source);
        let weighted = u64::from(times16(times16(65_535, cs), a));
        let value = ((weighted * 65_535 + u64::from(a) / 2) / u64::from(a)).min(65_535) as u32;
        assert_eq!(
            sample_of(&wide, 0, 0, i),
            held(value, narrow.data[i]),
            "channel {i}"
        );
    }
    assert_eq!(
        sample_of(&wide, 0, 0, 3),
        held(a, narrow.data[3]),
        "the alpha"
    );

    // A fractional alpha and coverage over a half-transparent backdrop, the
    // whole of the straight-alpha branch at sixteen bits.
    let backdrop = [40u8, 120, 200, 128];
    let mut narrow = Canvas::new(1, 1, PixelFormat::Rgba8, Color::TRANSPARENT);
    narrow.data.copy_from_slice(&backdrop);
    let mut wide = narrow.widened();
    let cover = mask_of(1, 1, |_, _| 200);
    let colour = Color::rgb(250, 10, 128);
    narrow.fill_mask(&cover, colour, 0.7);
    wide.fill_mask(&cover, colour, 0.7);
    let level = (0.7f64 * 255.0).round() as u8;
    let today_alpha = {
        // The effective alpha's own byte, from a canvas: the same fill onto
        // an opaque black grey reads `mul255(effective, 255)`, which is it.
        let mut probe = Canvas::new(1, 1, PixelFormat::Gray8, Color::BLACK);
        probe.fill_mask(&cover, Color::WHITE, 0.7);
        probe.data[0]
    };
    let a = held(
        times16(times16(widened(200), 65_535), held(sixteen(0.7), level)),
        today_alpha,
    );
    let own = widened(backdrop[3]);
    let union = a + times16(own, 65_535 - a);
    for (i, source) in [250u8, 10, 128].into_iter().enumerate() {
        let (cs, cb) = (widened(source), widened(backdrop[i]));
        let blended = times16(65_535 - own, cs) + times16(own, cs);
        let weighted =
            u64::from(times16(blended, a)) + u64::from(times16(times16(cb, own), 65_535 - a));
        let value =
            ((weighted * 65_535 + u64::from(union) / 2) / u64::from(union)).min(65_535) as u32;
        assert_eq!(
            sample_of(&wide, 0, 0, i),
            held(value, narrow.data[i]),
            "the straight-alpha branch, channel {i}"
        );
    }
    assert_eq!(
        sample_of(&wide, 0, 0, 3),
        held((a + times16(own, 65_535 - a)).min(65_535), narrow.data[3]),
        "the straight-alpha branch's alpha"
    );
}

/// **A 16-bit canvas extracts to every format**: to an 8-bit format its
/// 8-bit twin's extract, byte for byte; to a 16-bit one, samples whose top
/// bytes are that extract; to its own format its own samples; and where the
/// two formats are one relation apart at sixteen bits — the blue-first order,
/// an alpha dropped or made whole, a grey replicated — the samples moved as
/// that relation says, every bit kept. A rectangle hanging off the canvas is
/// transparent there at both depths.
#[test]
fn a_sixteen_bit_canvas_extracts_to_every_format() {
    let ramp = mask_of(16, 16, |x, y| ((x * 16 + y) * 255 / 255) as u8);
    let targets: Vec<PixelFormat> = formats()
        .into_iter()
        .flat_map(|format| [format, format.wide()])
        .collect();
    for source in formats().into_iter().map(PixelFormat::wide) {
        let mut canvas = Canvas::new(16, 16, source, Color::rgb(30, 160, 220));
        canvas.fill_mask(
            &ramp,
            Color {
                r: 200,
                g: 40,
                b: 90,
                a: 180,
            },
            0.63,
        );
        let twin = canvas.narrowed();
        for &target in &targets {
            let what = format!("{source:?} to {target:?}");
            let got = canvas.extract((-3, 2), 16, 16, target);
            let today = twin.extract((-3, 2), 16, 16, target.narrow());
            if target.is_wide() {
                tops_are(&got, &today, &what);
            } else {
                assert_eq!(got.data, today.data, "{what}");
            }
            if target == source {
                let whole = canvas.extract((0, 0), 16, 16, target);
                assert_eq!(whole.data, canvas.data, "{what}: its own samples");
            }
        }
    }

    // The relations that keep every bit.
    let mut rgba = Canvas::new(8, 8, PixelFormat::Rgba16, Color::TRANSPARENT);
    rgba.fill_mask(
        &mask_of(8, 8, |x, y| (x * 32 + y * 3) as u8),
        Color {
            r: 7,
            g: 99,
            b: 201,
            a: 77,
        },
        0.41,
    );
    let bgra = rgba.extract((0, 0), 8, 8, PixelFormat::Bgra16);
    let rgb = rgba.extract((0, 0), 8, 8, PixelFormat::Rgb16);
    let back = bgra.extract((0, 0), 8, 8, PixelFormat::Rgba16);
    assert_eq!(back.data, rgba.data, "the blue-first order and back");
    for y in 0..8 {
        for x in 0..8 {
            for (i, j) in [(0, 2), (1, 1), (2, 0), (3, 3)] {
                assert_eq!(sample_of(&bgra, x, y, i), sample_of(&rgba, x, y, j));
            }
            for i in 0..3 {
                assert_eq!(sample_of(&rgb, x, y, i), sample_of(&rgba, x, y, i));
            }
        }
    }
    let mut grey = Canvas::new(8, 8, PixelFormat::Gray16, Color::BLACK);
    grey.fill_mask(
        &mask_of(8, 8, |x, y| (x * 31 + y * 5) as u8),
        Color::WHITE,
        0.73,
    );
    let light = grey.extract((0, 0), 8, 8, PixelFormat::Rgba16);
    for y in 0..8 {
        for x in 0..8 {
            let v = sample_of(&grey, x, y, 0);
            for i in 0..3 {
                assert_eq!(sample_of(&light, x, y, i), v, "a grey replicated");
            }
            assert_eq!(sample_of(&light, x, y, 3), 65_535, "made whole");
        }
    }
    // Off the canvas: transparent.
    let off = rgba.extract((6, 6), 8, 8, PixelFormat::Rgba16);
    assert_eq!(sample_of(&off, 7, 7, 3), 0);
    assert_eq!(
        off.pixel16(7, 7),
        Some(Color16 {
            r: 0,
            g: 0,
            b: 0,
            a: 0
        })
    );
}

/// **Every operation on a 16-bit canvas tops out at its 8-bit twin's**, in
/// every format: fills under modes, alphas, channel sets and inks; a
/// sampled pixel and a pixel of tints; a non-isolated group adopting its
/// backdrop, painted, knocked out, its backdrop removed and composited back
/// under a mode, a mask and an alpha; an isolated group; an uncoloured cell
/// recoloured and composited in a colour and in an ink; a read as a mask of
/// each kind; and a read of any pixel.
#[test]
fn every_operation_on_a_sixteen_bit_canvas_tops_out_at_its_eight_bit_twin() {
    let ramp = mask_of(24, 24, |x, y| ((x * 11 + y * 7) % 256) as u8);
    let square = Mask {
        x0: 4,
        y0: 5,
        width: 10,
        height: 9,
        data: (0..90u32).map(|i| (i * 255 / 89) as u8).collect(),
        outside: 0,
    };
    let colour = Color {
        r: 210,
        g: 40,
        b: 90,
        a: 200,
    };
    for format in formats() {
        let mut narrow = Canvas::new(24, 24, format, Color::rgb(240, 230, 200));
        let mut wide = Canvas::new(24, 24, format.wide(), Color::rgb(240, 230, 200));
        tops_are(&wide, &narrow, &format!("{format:?} as made"));
        let channels = narrow.channel(0).map(|_| ()).is_some();
        assert!(channels, "{format:?}");

        for (mode, alpha) in [
            (BlendMode::Normal, 1.0),
            (BlendMode::Normal, 0.37),
            (BlendMode::Multiply, 0.8),
            (BlendMode::Screen, 0.5),
            (BlendMode::Difference, 1.0),
            (BlendMode::Hue, 0.9),
            (BlendMode::Luminosity, 0.6),
        ] {
            narrow.fill_mask_inked(&ramp, colour, Some([20, 200, 60, 10]), alpha, mode);
            wide.fill_mask_inked(&ramp, colour, Some([20, 200, 60, 10]), alpha, mode);
            tops_are(
                &wide,
                &narrow,
                &format!("{format:?} filled under {mode:?} at {alpha}"),
            );
        }
        for unmarked in [Unmarked::Kept, Unmarked::Grouped] {
            for target in [&mut narrow, &mut wide] {
                target.set_marked(Channels::of([0, 2]));
                target.set_unmarked(unmarked);
            }
            for mode in [BlendMode::Normal, BlendMode::Multiply] {
                narrow.fill_mask(&square, Color::rgb(10, 250, 120), 0.7);
                wide.fill_mask(&square, Color::rgb(10, 250, 120), 0.7);
                narrow.fill_mask_with(&square, Color::rgb(90, 20, 220), 0.55, mode);
                wide.fill_mask_with(&square, Color::rgb(90, 20, 220), 0.55, mode);
                tops_are(
                    &wide,
                    &narrow,
                    &format!("{format:?} under a set, {unmarked:?}, {mode:?}"),
                );
            }
            for target in [&mut narrow, &mut wide] {
                target.set_marked(Channels::ALL);
                target.set_unmarked(Unmarked::Kept);
            }
        }
        for target in [&mut narrow, &mut wide] {
            target.blend_pixel_inked(3, 4, colour, None, 0.45, BlendMode::Normal);
            target.blend_pixel_inked(5, 4, colour, Some([1, 2, 3, 4]), 1.0, BlendMode::Darken);
            target.blend_tints(7, 9, &[30, 60, 90, 120, 200, 40], 0.65, BlendMode::Normal);
            target.blend_pixel_level(9, 9, colour, None, 131, BlendMode::Normal);
        }
        tops_are(&wide, &narrow, &format!("{format:?} with sampled pixels"));

        // A non-isolated knockout group over the canvas, composited back.
        let group = |parent: Canvas| {
            let mut buffer =
                Canvas::new(14, 12, with_alpha(parent.format), Color::TRANSPARENT).at_origin(3, 4);
            if parent.format.is_wide() {
                buffer = Canvas::new(14, 12, with_alpha(parent.format).wide(), Color::TRANSPARENT)
                    .at_origin(3, 4);
            }
            buffer.adopt_backdrop(parent);
            buffer.fill_mask(
                &square,
                Color {
                    r: 5,
                    g: 140,
                    b: 250,
                    a: 230,
                },
                0.8,
            );
            let element = buffer.begin_knockout(&mask_of(24, 24, |x, _| (x * 10).min(255) as u8));
            buffer.fill_mask_with(&square, Color::rgb(250, 250, 20), 0.6, BlendMode::Overlay);
            buffer.end_knockout(element);
            let mut parent = buffer.release_parent().expect("the parent");
            buffer.remove_backdrop(&parent);
            parent.composite(&buffer, (3, 4), 0.85, BlendMode::Normal, Some(&ramp), None);
            (parent, buffer)
        };
        let (n, n_buffer) = group(narrow);
        let (w, w_buffer) = group(wide);
        tops_are(&w_buffer, &n_buffer, &format!("{format:?}'s group buffer"));
        narrow = n;
        wide = w;
        tops_are(
            &wide,
            &narrow,
            &format!("{format:?} under a non-isolated group"),
        );

        // An isolated group under a mode.
        let isolated = |mut parent: Canvas| {
            let buffer_format = if parent.format.is_wide() {
                with_alpha(parent.format).wide()
            } else {
                with_alpha(parent.format)
            };
            let mut buffer = Canvas::new(10, 10, buffer_format, Color::TRANSPARENT).at_origin(8, 8);
            buffer.fill_mask(
                &ramp,
                Color {
                    r: 0,
                    g: 90,
                    b: 180,
                    a: 255,
                },
                0.9,
            );
            parent.composite(&buffer, (8, 8), 0.7, BlendMode::Multiply, None, None);
            parent
        };
        narrow = isolated(narrow);
        wide = isolated(wide);
        tops_are(
            &wide,
            &narrow,
            &format!("{format:?} under an isolated group"),
        );

        // An uncoloured cell, in a colour and in an ink.
        let cell = |wide: bool| {
            let format = if wide {
                PixelFormat::GrayA16
            } else {
                PixelFormat::GrayA8
            };
            let mut cell = Canvas::new(6, 6, format, Color::TRANSPARENT);
            cell.fill_mask(
                &mask_of(6, 6, |x, y| ((x + y) * 40) as u8),
                Color::BLACK,
                1.0,
            );
            cell
        };
        let ink = PlateInk::process(Spots::new(2).expect("under the cap"), [200, 10, 30, 0]);
        narrow.composite_tinted(
            &cell(false),
            Color::rgb(0, 128, 255),
            (1, 15),
            0.9,
            BlendMode::Normal,
            None,
            None,
        );
        wide.composite_tinted(
            &cell(true),
            Color::rgb(0, 128, 255),
            (1, 15),
            0.9,
            BlendMode::Normal,
            None,
            None,
        );
        narrow.composite_inked(
            &cell(false),
            &ink,
            (15, 1),
            0.75,
            BlendMode::Normal,
            None,
            None,
        );
        wide.composite_inked(
            &cell(true),
            &ink,
            (15, 1),
            0.75,
            BlendMode::Normal,
            None,
            None,
        );
        tops_are(
            &wide,
            &narrow,
            &format!("{format:?} under an uncoloured cell"),
        );
        let mut cell8 = cell(false);
        let mut cell16 = cell(true);
        cell8.recolor(Color::rgb(77, 66, 55));
        cell16.recolor(Color::rgb(77, 66, 55));
        tops_are(&cell16, &cell8, "a recoloured cell");
        narrow.fill_mask_plates(&square, &ink, 0.5, BlendMode::Normal);
        wide.fill_mask_plates(&square, &ink, 0.5, BlendMode::Normal);
        tops_are(&wide, &narrow, &format!("{format:?} filled in an ink"));

        for kind in [MaskKind::Luminosity, MaskKind::Alpha] {
            let a = narrow.to_mask((0, 0), kind, None);
            let b = wide.to_mask((0, 0), kind, None);
            assert_eq!(a.data, b.data, "{format:?} read as a {kind:?} mask");
        }
        for y in 0..24 {
            for x in 0..24 {
                assert_eq!(
                    wide.pixel(x, y),
                    narrow.pixel(x, y),
                    "{format:?} ({x}, {y})"
                );
                let wide_colour = wide.pixel16(x, y).expect("on the canvas");
                assert_eq!(
                    Some(wide_colour.top()),
                    narrow.pixel(x, y),
                    "{format:?} ({x}, {y})"
                );
            }
        }
    }
}

/// A widened colour is its byte in both halves, and its top bytes are the
/// colour; `widen` is `257·b`.
#[test]
fn a_widened_colour_tops_out_at_itself() {
    for b in 0..=255u8 {
        assert_eq!(u32::from(widen(b)), widened(b));
    }
    let colour = Color {
        r: 1,
        g: 128,
        b: 255,
        a: 77,
    };
    assert_eq!(Color16::widen(colour).top(), colour);
    assert_eq!(
        Color16::widen(colour),
        Color16 {
            r: 257,
            g: 32_896,
            b: 65_535,
            a: 19_789
        }
    );
}

/// **A 16-bit canvas blends by the modes at sixteen bits**: an opaque source
/// at full coverage and alpha over an opaque backdrop whose samples refine
/// their bytes leaves each channel the mode's answer at sixteen bits —
/// `apply16` on light, complemented on ink, `apply_nonseparable16` over a
/// light pixel's three channels — and each top byte the 8-bit canvas's.
#[test]
fn a_sixteen_bit_canvas_blends_by_the_modes_at_sixteen_bits() {
    let full = mask_of(1, 1, |_, _| 255);
    let backdrop = [12_345u32, 40_000, 61_000];
    let source = Color::rgb(200, 30, 120);
    let cs = [200u8, 30, 120].map(widened);
    let separable = [
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
    ];
    let light = |samples: &[u32]| {
        let mut canvas = Canvas::new(1, 1, PixelFormat::Rgb16, Color::BLACK);
        for (i, value) in samples.iter().enumerate() {
            canvas.data[2 * i..2 * i + 2].copy_from_slice(&(*value as u16).to_be_bytes());
        }
        canvas
    };
    for mode in separable {
        let mut wide = light(&backdrop);
        let mut narrow = wide.narrowed();
        wide.fill_mask_with(&full, source, 1.0, mode);
        narrow.fill_mask_with(&full, source, 1.0, mode);
        tops_are(&wide, &narrow, &format!("{mode:?}"));
        for i in 0..3 {
            assert_eq!(
                sample_of(&wide, 0, 0, i),
                mode.apply16(backdrop[i], cs[i]),
                "{mode:?}, channel {i}"
            );
        }
    }
    for mode in [
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ] {
        let mut wide = light(&backdrop);
        let mut narrow = wide.narrowed();
        wide.fill_mask_with(&full, source, 1.0, mode);
        narrow.fill_mask_with(&full, source, 1.0, mode);
        tops_are(&wide, &narrow, &format!("{mode:?}"));
        let expected = mode.apply_nonseparable16(backdrop, cs);
        for (i, value) in expected.into_iter().enumerate() {
            assert_eq!(sample_of(&wide, 0, 0, i), value, "{mode:?}, channel {i}");
        }
    }
    // Ink enters and leaves a separable mode complemented.
    let inks = [5_000u32, 30_000, 47_000, 2_000];
    let ink = [180u8, 20, 90, 10];
    for mode in [BlendMode::Multiply, BlendMode::Screen, BlendMode::ColorBurn] {
        let mut wide = Canvas::new(1, 1, PixelFormat::CmykA16, Color::WHITE);
        for (i, value) in inks.iter().enumerate() {
            wide.data[2 * i..2 * i + 2].copy_from_slice(&(*value as u16).to_be_bytes());
        }
        let mut narrow = wide.narrowed();
        wide.fill_mask_inked(&full, Color::BLACK, Some(ink), 1.0, mode);
        narrow.fill_mask_inked(&full, Color::BLACK, Some(ink), 1.0, mode);
        tops_are(&wide, &narrow, &format!("{mode:?} on ink"));
        for i in 0..4 {
            let expected = 65_535 - mode.apply16(65_535 - inks[i], 65_535 - widened(ink[i]));
            assert_eq!(
                sample_of(&wide, 0, 0, i),
                expected,
                "{mode:?} on ink, channel {i}"
            );
        }
    }
}

/// **A 16-bit canvas composites an edge at the precision the sweep
/// measured** (RC-07.5): white filled over black through [`fill_wide`]'s
/// mask of a slanted shape leaves every pixel its coverage at sixteen bits,
/// `min(16·units, 65 535)`, its top byte the 8-bit fill's byte; and an 8-bit
/// canvas filled through the wide mask is the 8-bit fill.
#[test]
fn a_sixteen_bit_canvas_composites_an_edge_at_the_sweep_s_precision() {
    use crate::{fill, fill_wide, FillRule, Path};
    let mut path = Path::new();
    path.move_to(1.3, 0.7);
    path.line_to(14.6, 3.2);
    path.line_to(9.1, 15.4);
    path.close();
    let wide_mask = fill_wide(&path, FillRule::NonZero, 0, 0, 16, 16, 0.1, None);
    let mask = fill(&path, FillRule::NonZero, 0, 0, 16, 16, 0.1, None);
    let mut wide = Canvas::new(16, 16, PixelFormat::Gray16, Color::BLACK);
    let mut narrow = Canvas::new(16, 16, PixelFormat::Gray8, Color::BLACK);
    wide.fill_wide_mask_inked(&wide_mask, Color::WHITE, None, None, 1.0, BlendMode::Normal);
    narrow.fill_mask_inked(&mask, Color::WHITE, None, 1.0, BlendMode::Normal);
    tops_are(&wide, &narrow, "a slanted edge");
    let mut refined = 0;
    for y in 0..16 {
        for x in 0..16 {
            let coverage = u32::from(wide_mask.data[(y * 16 + x) as usize]);
            assert_eq!(sample_of(&wide, x, y, 0), coverage, "({x}, {y})");
            refined += usize::from(coverage & 255 != coverage >> 8);
        }
    }
    assert!(refined > 0, "an edge that refines no byte shows nothing");
    let mut through = Canvas::new(16, 16, PixelFormat::Gray8, Color::BLACK);
    through.fill_wide_mask_inked(&wide_mask, Color::WHITE, None, None, 1.0, BlendMode::Normal);
    assert_eq!(
        through.data, narrow.data,
        "an 8-bit canvas through the wide mask"
    );
}

/// Bytes scattered over `data` by a xorshift from `seed`, the same each run.
fn scatter(data: &mut [u8], mut seed: u32) {
    for byte in data {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        *byte = (seed >> 24) as u8;
    }
}

/// **A soft mask read at sixteen bits tops out at the 8-bit mask**
/// (`docs/design/sixteen-bit.md`, "Groups, soft masks and knockout"): over
/// every format, a luminosity and an alpha mask of a 16-bit canvas of
/// scattered samples have [`Canvas::to_mask`]'s bytes as their top bytes,
/// and an 8-bit canvas's wide mask is its mask widened. On `Rgba16` each
/// sample is computed here: `Lum` of its light at sixteen bits — 0.30, 0.59
/// and 0.11 — held to the mask's byte, or its alpha; and a transfer maps the
/// byte and is widened.
#[test]
fn a_sixteen_bit_soft_mask_tops_out_at_the_eight_bit_mask() {
    let at = (4, 9);
    let scattered = |format: PixelFormat| {
        let mut canvas = Canvas::new(23, 5, format, Color::TRANSPARENT).at_origin(at.0, at.1);
        scatter(&mut canvas.data, 0x2545_F491);
        canvas
    };
    for format in formats() {
        for kind in [MaskKind::Luminosity, MaskKind::Alpha] {
            let what = format!("{kind:?} of {format:?}");
            let wide = scattered(format.wide());
            let bytes = wide.to_mask(at, kind, None);
            let read = wide.to_wide_mask(at, kind, None, None);
            assert_eq!(
                (read.x0, read.y0, read.width, read.height),
                (bytes.x0, bytes.y0, bytes.width, bytes.height),
                "{what}"
            );
            assert_eq!(read.narrow().data, bytes.data, "{what}: the top bytes");
            let narrow = wide.narrowed();
            assert_eq!(narrow.to_mask(at, kind, None).data, bytes.data, "{what}");
            let widened_read: Vec<u16> = bytes.data.iter().map(|b| widen(*b)).collect();
            assert_eq!(
                narrow.to_wide_mask(at, kind, None, None).data,
                widened_read,
                "{what}: an 8-bit canvas's, widened"
            );
        }
    }

    let canvas = scattered(PixelFormat::Rgba16);
    let bytes = canvas.to_mask(at, MaskKind::Luminosity, None);
    let lum = canvas.to_wide_mask(at, MaskKind::Luminosity, None, None);
    let alpha = canvas.to_wide_mask(at, MaskKind::Alpha, None, None);
    for y in 0..5 {
        for x in 0..23 {
            let i = (y * 23 + x) as usize;
            let s = |c: usize| u64::from(sample_of(&canvas, x, y, c));
            let light = ((s(0) * 300 + s(1) * 590 + s(2) * 110 + 500) / 1000) as u32;
            assert_eq!(
                u32::from(lum.data[i]),
                held(light, bytes.data[i]),
                "Lum at ({x}, {y})"
            );
            assert_eq!(u64::from(alpha.data[i]), s(3), "the alpha at ({x}, {y})");
        }
    }
    assert!(
        lum.data
            .iter()
            .zip(&bytes.data)
            .any(|(wide, byte)| *wide != widen(*byte)),
        "a luminosity that refines no byte shows nothing"
    );
    let mut inverse = [0u8; 256];
    for (i, slot) in inverse.iter_mut().enumerate() {
        *slot = 255 - i as u8;
    }
    let mapped = canvas.to_mask(at, MaskKind::Luminosity, Some(&inverse));
    let mapped_wide: Vec<u16> = mapped.data.iter().map(|b| widen(*b)).collect();
    assert_eq!(
        canvas
            .to_wide_mask(at, MaskKind::Luminosity, Some(&inverse), None)
            .data,
        mapped_wide,
        "a transfer of 256 entries maps the byte"
    );
    // The same inversion at 65 536 entries: each sample of the mask maps at
    // sixteen bits, `65 535 − S`, held to the byte the table maps its byte to.
    let inverse16: Vec<u16> = (0..=65_535u32).map(|s| (65_535 - s) as u16).collect();
    let through = canvas.to_wide_mask(at, MaskKind::Luminosity, Some(&inverse), Some(&inverse16));
    for (i, (got, value)) in through.data.iter().zip(&lum.data).enumerate() {
        let byte = mapped.data[i];
        assert_eq!(
            u32::from(*got),
            held(65_535 - u32::from(*value), byte),
            "a transfer of 65 536 entries at sample {i}"
        );
        assert_eq!((*got >> 8) as u8, byte, "its top byte at sample {i}");
    }
}

/// **A composite through a mask at sixteen bits tops out at the composite
/// through its bytes** ([`Canvas::composite_wide_mask`] and its tinted and
/// inked forms): over every format, a 16-bit group of scattered samples
/// composited at a fraction of opacity through a mask of scattered 16-bit
/// coverage tops out at its 8-bit twin composited through the mask's top
/// bytes, and refines below a byte somewhere; an 8-bit canvas composites
/// through the top bytes.
#[test]
fn a_composite_through_a_sixteen_bit_mask_tops_out_at_its_eight_bit_twin() {
    use crate::WideMask;
    let mut mask = WideMask::empty(0, 0, 12, 10);
    let mut coverage = vec![0u8; mask.data.len() * 2];
    scatter(&mut coverage, 0x0BAD_5EED);
    for (slot, pair) in mask.data.iter_mut().zip(coverage.chunks_exact(2)) {
        *slot = u16::from_be_bytes([pair[0], pair[1]]);
    }
    let bytes = mask.narrow();
    let page = Color::rgb(30, 140, 220);
    let tint = Color::rgb(250, 90, 10);
    let ink = |format: PixelFormat| match format {
        PixelFormat::Plates { spots } => PlateInk::process(spots, [200, 10, 30, 0]),
        _ => PlateInk::process(Spots::new(0).expect("under the cap"), [200, 10, 30, 0]),
    };
    for format in formats() {
        let mut src =
            Canvas::new(9, 7, with_alpha(format).wide(), Color::TRANSPARENT).at_origin(2, 1);
        scatter(&mut src.data, 0x1357_9BDF);
        let twin = src.narrowed();
        for how in ["own", "tinted", "inked"] {
            let what = format!("{how} onto {format:?}");
            let mut wide = Canvas::new(12, 10, format.wide(), page);
            let mut narrow = Canvas::new(12, 10, format, page);
            let mut through = Canvas::new(12, 10, format, page);
            let (alpha, mode) = (0.8, BlendMode::Normal);
            match how {
                "own" => {
                    wide.composite_wide_mask(&src, (2, 1), alpha, mode, Some(&mask), None);
                    narrow.composite(&twin, (2, 1), alpha, mode, Some(&bytes), None);
                    through.composite_wide_mask(&twin, (2, 1), alpha, mode, Some(&mask), None);
                }
                "tinted" => {
                    wide.composite_tinted_wide_mask(
                        &src,
                        tint,
                        (2, 1),
                        alpha,
                        mode,
                        Some(&mask),
                        None,
                    );
                    narrow.composite_tinted(&twin, tint, (2, 1), alpha, mode, Some(&bytes), None);
                    through.composite_tinted_wide_mask(
                        &twin,
                        tint,
                        (2, 1),
                        alpha,
                        mode,
                        Some(&mask),
                        None,
                    );
                }
                _ => {
                    let ink = ink(format);
                    wide.composite_inked_wide_mask(
                        &src,
                        &ink,
                        (2, 1),
                        alpha,
                        mode,
                        Some(&mask),
                        None,
                    );
                    narrow.composite_inked(&twin, &ink, (2, 1), alpha, mode, Some(&bytes), None);
                    through.composite_inked_wide_mask(
                        &twin,
                        &ink,
                        (2, 1),
                        alpha,
                        mode,
                        Some(&mask),
                        None,
                    );
                }
            }
            tops_are(&wide, &narrow, &what);
            assert_ne!(
                wide.data,
                narrow.widened().data,
                "{what}: nothing refined below a byte"
            );
            assert_eq!(through.data, narrow.data, "{what}: an 8-bit canvas");
        }
    }
}

/// **A 16-bit stripe composite tops out at the 8-bit one** (RC-10.3,
/// `docs/design/lcd-text.md`): on every format, through a stripe mask of
/// coverages apart and alike, under modes, alphas and a set in force, and in
/// a non-isolated group's buffer, a 16-bit canvas's top bytes are the 8-bit
/// canvas's after the same composites. And on a 16-bit canvas of red, green
/// and blue each colour channel's samples are the 16-bit fill's through a
/// mask of that channel's coverage alone, and the alpha's the fill's through
/// a mask of the mean coverage, `(r + g + b + 1) / 3`, so the low bytes
/// refine as a grey fill's do.
#[test]
fn a_sixteen_bit_stripe_composite_tops_out_at_the_eight_bit_one() {
    use crate::stripes::StripeMask;
    let mut stripes = StripeMask::empty(-2, 1, 20, 18);
    for (i, pixel) in (0u32..).zip(stripes.data.iter_mut()) {
        *pixel = match i % 6 {
            0 => [(i * 41 % 256) as u8; 3],
            1 => [255, (i * 7 % 256) as u8, 0],
            _ => [
                (i * 37 % 256) as u8,
                ((i * 91 + 13) % 256) as u8,
                ((i * 53 + 200) % 256) as u8,
            ],
        };
    }
    let picked = |pick: &dyn Fn([u8; 3]) -> u8| Mask {
        x0: stripes.x0,
        y0: stripes.y0,
        width: stripes.width,
        height: stripes.height,
        data: stripes.data.iter().map(|&pixel| pick(pixel)).collect(),
        outside: 0,
    };
    let colour = Color {
        r: 210,
        g: 40,
        b: 90,
        a: 200,
    };
    let ink = Some([20, 200, 60, 10]);
    let ramp = mask_of(16, 16, |x, y| ((x * 11 + y * 7) % 256) as u8);
    for format in formats() {
        let mut narrow = Canvas::new(16, 16, format, Color::rgb(240, 230, 200));
        let mut wide = Canvas::new(16, 16, format.wide(), Color::rgb(240, 230, 200));
        for target in [&mut narrow, &mut wide] {
            target.fill_mask(&ramp, Color::rgb(90, 20, 220), 0.6);
        }
        for (mode, colour, alpha) in [
            (BlendMode::Normal, Color::rgb(30, 200, 120), 1.0),
            (BlendMode::Normal, colour, 0.37),
            (BlendMode::Multiply, colour, 0.8),
            (BlendMode::Hue, colour, 0.9),
        ] {
            narrow.fill_stripes_inked(&stripes, colour, ink, alpha, mode);
            wide.fill_stripes_inked(&stripes, colour, ink, alpha, mode);
            tops_are(
                &wide,
                &narrow,
                &format!("{format:?} in stripes under {mode:?} at {alpha}"),
            );
        }
        for target in [&mut narrow, &mut wide] {
            target.set_marked(Channels::of([0, 2]));
            target.set_unmarked(Unmarked::Grouped);
            target.fill_stripes_inked(&stripes, colour, ink, 0.55, BlendMode::Screen);
        }
        tops_are(
            &wide,
            &narrow,
            &format!("{format:?} in stripes under a set"),
        );

        let group = |parent: Canvas| {
            let buffer_format = if parent.format.is_wide() {
                with_alpha(parent.format).wide()
            } else {
                with_alpha(parent.format)
            };
            let mut buffer = Canvas::new(12, 10, buffer_format, Color::TRANSPARENT).at_origin(2, 3);
            buffer.adopt_backdrop(parent);
            buffer.fill_stripes_inked(&stripes, colour, ink, 0.8, BlendMode::Normal);
            buffer
        };
        tops_are(
            &group(wide),
            &group(narrow),
            &format!("{format:?} in stripes in a non-isolated group"),
        );
    }

    for (format, starts) in [
        (PixelFormat::Rgb16, Color::rgb(250, 235, 90)),
        (PixelFormat::Rgba16, Color::rgb(250, 235, 90)),
        (PixelFormat::Rgba16, Color::TRANSPARENT),
        (PixelFormat::Bgr16, Color::rgb(250, 235, 90)),
        (PixelFormat::Bgra16, Color::TRANSPARENT),
    ] {
        let mut start = Canvas::new(16, 16, format, starts);
        start.fill_mask(&ramp, Color::rgb(90, 20, 220), 0.6);
        let (red_at, blue_at) = if format.is_blue_first() {
            (2, 0)
        } else {
            (0, 2)
        };
        for alpha in [1.0, 0.5] {
            let alone = |pick: &dyn Fn([u8; 3]) -> u8| {
                let mut canvas = start.clone();
                canvas.fill_mask(&picked(pick), colour, alpha);
                canvas
            };
            let red = alone(&|[r, _, _]| r);
            let green = alone(&|[_, g, _]| g);
            let blue = alone(&|[_, _, b]| b);
            let grey =
                alone(&|[r, g, b]| ((u32::from(r) + u32::from(g) + u32::from(b) + 1) / 3) as u8);
            let mut striped = start.clone();
            striped.fill_stripes_inked(&stripes, colour, None, alpha, BlendMode::Normal);
            let mut refined = 0;
            for y in 0..16 {
                for x in 0..16 {
                    let what = format!("{format:?} over {starts:?} at {alpha}: ({x}, {y})");
                    let red_sample = sample_of(&striped, x, y, red_at);
                    assert_eq!(red_sample, sample_of(&red, x, y, red_at), "{what}, red");
                    assert_eq!(
                        sample_of(&striped, x, y, 1),
                        sample_of(&green, x, y, 1),
                        "{what}, green"
                    );
                    assert_eq!(
                        sample_of(&striped, x, y, blue_at),
                        sample_of(&blue, x, y, blue_at),
                        "{what}, blue"
                    );
                    if format.has_alpha() {
                        assert_eq!(
                            sample_of(&striped, x, y, 3),
                            sample_of(&grey, x, y, 3),
                            "{what}, alpha"
                        );
                    }
                    refined += usize::from(red_sample & 255 != red_sample >> 8);
                }
            }
            assert!(refined > 0, "{format:?} at {alpha}: no low byte refines");
        }
    }
}

/// **A 16-bit composite of plates tops out at the 8-bit one**
/// (`docs/design/sixteen-bit.md`, "Plates composited"): plates of every tint, scattered
/// at sixteen bits, composited into every format, by spots whose colours are given at
/// sixteen bits, by bytes alone and not at all. The low bytes are the design's closed form:
/// each channel of light is what the process tints leave of it, and then what each spot
/// leaves of that at its tint, every step held to the byte it has at eight bits.
#[test]
fn a_sixteen_bit_composite_of_plates_tops_out_at_the_eight_bit_one() {
    let format = PixelFormat::Plates {
        spots: Spots::new(3).expect("under the cap"),
    };
    let mut wide = Canvas::new(64, 64, format.wide(), Color::WHITE).at_origin(-3, 5);
    scatter(&mut wide.data, 29);
    let narrow = wide.narrowed();
    // What a channel is at a tint, as a fraction: falling light and rising ink.
    let light = |t: f64, rate: f64| 1.0 - t * rate;
    let ink = |t: f64, rate: f64| t * t * rate;
    let rates = [[0.9, 0.31, 0.62], [0.2, 0.77, 0.5]];
    let inks = [[0.1, 0.8, 0.33, 0.0], [0.47, 0.0, 0.6, 0.25]];
    let colour = |which: usize, is_wide: bool| {
        let (mut colour, mut finer) = (SpotColour::white(), WideSpotColour::white());
        for t in 0..256 {
            let tint = t as f64 / 255.0;
            let light = rates[which].map(|rate| light(tint, rate));
            let ink = inks[which].map(|rate| ink(tint, rate));
            let byte = |x: f64| (x * 255.0).round() as u8;
            (colour.light[t], colour.ink[t]) = (light.map(byte), ink.map(byte));
            let sixteen = |x: f64| held(sixteen(x), byte(x)) as u16;
            (finer.light[t], finer.ink[t]) = (light.map(sixteen), ink.map(sixteen));
        }
        colour.wide = is_wide.then(|| Box::new(finer));
        colour
    };
    // The third channel has no colour given, and is read as white.
    let spots = [colour(0, true), colour(1, true)];
    let bytes_alone = [colour(0, false), colour(1, false)];
    for to in formats() {
        if matches!(to, PixelFormat::Plates { .. }) {
            continue;
        }
        for (what, spots) in [("at sixteen bits", &spots), ("by bytes", &bytes_alone)] {
            let composite = wide.composite_plates_into(to.wide(), spots);
            assert_eq!(composite.format, to.wide());
            assert_eq!(composite.origin(), wide.origin());
            let today = narrow.composite_plates_into(to, spots);
            tops_are(&composite, &today, &format!("{to:?} {what}"));
            assert_eq!(
                wide.composite_plates_into(to, spots).data,
                today.data,
                "{to:?} {what}: out of sixteen bits into eight"
            );
        }
    }

    // Each step's byte is the 8-bit composite of the plates so far.
    let composite = wide.composite_plates_into(PixelFormat::Rgb16, &spots);
    let steps = [0, 1, 2].map(|n| narrow.composite_plates_into(PixelFormat::Rgb8, &spots[..n]));
    let mut refined = 0;
    for y in 0..64 {
        for x in 0..64 {
            let at = |i: usize| sample_of(&wide, x, y, i);
            for i in 0..3 {
                let byte = |step: &Canvas| step.data[(y as usize * 64 + x as usize) * 3 + i];
                let process = times16(65_535 - at(i), 65_535 - at(3));
                let mut left = held(process, byte(&steps[0]));
                for (which, spot) in spots.iter().enumerate() {
                    // The mean of the two entries that the tint is between, at sixteen bits.
                    let tint = at(4 + which);
                    let finer = spot.wide.as_ref().expect("given at sixteen bits");
                    let entry = |t: u32| f64::from(finer.light[t.min(255) as usize][i]);
                    let (under, part) = (tint / 257, f64::from(tint % 257) / 257.0);
                    let mean = entry(under) * (1.0 - part) + entry(under + 1) * part;
                    let alone = spot.light[(tint >> 8) as usize][i];
                    let alone = held(mean.round() as u32, alone);
                    left = held(times16(left, alone), byte(&steps[which + 1]));
                }
                let is = sample_of(&composite, x, y, i);
                assert!(
                    is.abs_diff(left) <= 2,
                    "channel {i} at ({x}, {y}): {is} for {left}"
                );
                refined += u32::from(is != widened(byte(&steps[2])));
            }
        }
    }
    assert!(
        refined > 10_000,
        "{refined} of 12 288 samples say more than their byte"
    );
}
