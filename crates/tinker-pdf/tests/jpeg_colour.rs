//! What a JPEG's components mean on a page (7.4.8, 8.9.5.2).
//!
//! `/DCTDecode` delivers the frame's components with its luminance transform
//! undone, and whether there is one is the stream's Adobe marker's to say, or
//! else `/ColorTransform`'s (Table 13). What a component's value is after that
//! is `/Decode`'s: nothing turns a CMYK sample over because a marker stands in
//! front of it. A JPEG *file* is another matter — one of four components under
//! Adobe's marker holds the complement of its ink (ISO/IEC 10918-6, 6.5.3) —
//! so a file placed as an image takes the `/Decode` that says so.
//!
//! Every frame here is made byte by byte, flat in each component but for the
//! lossless ones, whose samples are told apart, and every page is held to its
//! twin: the same samples, written as a plain stream in the same space under the
//! same `/Decode`; or to the samples themselves.

mod codec_support;
mod written_support;

use codec_support::{flat_jpeg, lossless_jpeg};
use tinker_pdf::{Bitmap, Document, NotCarried, PixelFormat, RenderOptions, SampleCodec};
use tinker_pdf_cos::{DocumentBuilder, ImageData};
use tinker_pdf_filters::{jpeg_decode_as, JpegTransform};

/// The values the components of `dcs` are coded at: what the frame decodes to
/// with nothing converted.
fn coded(dcs: &[i32]) -> Vec<u8> {
    let image = jpeg_decode_as(&flat_jpeg(dcs, 8, None), 1 << 20, JpegTransform::None);
    image.expect("it decodes").data[..dcs.len()].to_vec()
}

/// A page of 8 by 8 points drawing `/Im0`, an 8 by 8 image of `keys` over
/// `data`.
fn page(keys: &str, data: &[u8]) -> Vec<u8> {
    let mut file = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 8]\n\
   /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 25 >>\nstream\nq 8 0 0 8 0 0 cm /Im0 Do Q\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /BitsPerComponent 8\n\
   {keys} /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    file.extend_from_slice(data);
    file.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
    file
}

/// The same image inline, in Table 93's short keys.
fn inline(keys: &str, filter: &str, data: &[u8]) -> Vec<u8> {
    let hex: String = data.iter().map(|byte| format!("{byte:02X}")).collect();
    let content = format!("q 8 0 0 8 0 0 cm BI /W 8 /H 8 /BPC 8 {keys} /F {filter} ID {hex}> EI Q");
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 8] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

fn render(file: &[u8], format: PixelFormat) -> Bitmap {
    let options = RenderOptions {
        format,
        ..RenderOptions::default()
    };
    let bitmap = Document::open(file.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&options);
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    bitmap
}

/// The colour of the page's middle pixel.
fn middle(bitmap: &Bitmap) -> [u8; 3] {
    let at = 4 * bitmap.stride + 4 * bitmap.components();
    [bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2]]
}

/// The first pixel of the page's one image, as `Page::images` lists it.
fn listed(file: &[u8]) -> Vec<u8> {
    let doc = Document::open(file.to_vec()).expect("it opens");
    let images = doc.page(0).expect("a page").images();
    let image = images.first().expect("an image");
    assert_eq!(image.codec, SampleCodec::Dct);
    assert_eq!(image.refused, None);
    let n = usize::from(image.components);
    assert_eq!(image.samples, image.samples[..n].repeat(64), "flat");
    image.samples[..n].to_vec()
}

/// T.871 clause 7's inverse of a luminance and two chromas, each cut to the
/// level below.
fn from_ycc(ycc: &[u8]) -> [u8; 3] {
    let [y, cb, cr] = [0, 1, 2].map(|c| f64::from(ycc[c]));
    let (cb, cr) = (cb - 128.0, cr - 128.0);
    [
        y + 1.402 * cr,
        y - 0.344_136_286 * cb - 0.714_136_286 * cr,
        y + 1.772 * cb,
    ]
    .map(|v| v.clamp(0.0, 255.0) as u8)
}

/// **Whether a JPEG's components are a luminance coding is its marker's to
/// say, and `/ColorTransform`'s where it has none** (Table 13): three
/// components are YCbCr by default and coded RGB under a flag or an entry of
/// 0, four are CMYK by default and YCCK under a flag of 2 or an entry of 1,
/// and the marker outranks the entry. `Page::images` lists the samples the
/// filter delivers, and the page, from an XObject and an inline image alike,
/// draws what a plain stream of them draws.
#[test]
fn a_jpegs_components_are_read_as_its_marker_or_its_entry_says() {
    let dcs = [-14, -19, 36, -25];
    for (flag, entry, expect) in [
        (None, None, [true, false]),
        (None, Some(0), [false, false]),
        (None, Some(1), [true, true]),
        (Some(0), None, [false, false]),
        (Some(0), Some(1), [false, false]),
        (Some(1), Some(0), [true, true]),
        (Some(2), None, [true, true]),
        (Some(2), Some(0), [true, true]),
    ] {
        for (n, converts) in [3usize, 4].into_iter().zip(expect) {
            let what = format!("{n} components, marked {flag:?}, stated {entry:?}");
            let levels = coded(&dcs[..n]);
            let rgb = from_ycc(&levels);
            let samples = match (n, converts) {
                (3, true) => rgb.to_vec(),
                (4, true) => [&rgb.map(|v| 255 - v)[..], &levels[3..]].concat(),
                _ => levels.clone(),
            };
            assert_eq!(
                samples != levels,
                converts,
                "{what}: the two are told apart"
            );
            let (space, short) = if n == 3 {
                ("/ColorSpace /DeviceRGB", "/CS /RGB")
            } else {
                ("/ColorSpace /DeviceCMYK", "/CS /CMYK")
            };
            let (parms, dp) = match entry {
                Some(value) => (
                    format!("/DecodeParms << /ColorTransform {value} >>"),
                    format!("/DP [null << /ColorTransform {value} >>]"),
                ),
                None => (String::new(), String::new()),
            };
            let jpeg = flat_jpeg(&dcs[..n], 8, flag);
            let twin = render(&page(space, &samples.repeat(64)), PixelFormat::Rgb8);
            for (route, file) in [
                (
                    "an XObject",
                    page(&format!("{space} {parms} /Filter /DCTDecode"), &jpeg),
                ),
                (
                    "inline",
                    inline(&format!("{short} {dp}"), "[/AHx /DCT]", &jpeg),
                ),
            ] {
                assert_eq!(listed(&file), samples, "{what}, {route}");
                let drawn = render(&file, PixelFormat::Rgb8);
                assert_eq!(drawn.data, twin.data, "{what}, {route}");
            }
        }
    }
}

/// **`/Decode` reads a JPEG's components as it reads any samples, whatever
/// marker is in the stream** (8.9.5.2): in its own grey, RGB and CMYK, with
/// Adobe's marker and without, the identity, the reversal, a reversal of some
/// components and a range each draw what the same samples draw as a plain
/// stream — at eight bits, and at sixteen from a frame of twelve.
#[test]
fn a_decode_reads_a_jpeg_in_its_own_colour_as_it_reads_samples() {
    let dcs = [-14, -19, 36, -25];
    let decodes: [(&str, [(f64, f64); 4]); 5] = [
        ("absent", [(0.0, 1.0); 4]),
        ("written out", [(0.0, 1.0); 4]),
        ("reversed", [(1.0, 0.0); 4]),
        (
            "partly reversed",
            [(1.0, 0.0), (0.0, 1.0), (1.0, 0.0), (0.0, 1.0)],
        ),
        ("a range", [(0.25, 0.5), (0.1, 0.9), (0.6, 0.2), (0.0, 0.7)]),
    ];
    for (n, space, flags) in [
        (1usize, "/DeviceGray", &[None][..]),
        (3, "/DeviceRGB", &[None, Some(0), Some(1)]),
        (4, "/DeviceCMYK", &[None, Some(0), Some(2)]),
    ] {
        for &flag in flags {
            for (which, decode) in &decodes {
                let what = format!("{space}, marked {flag:?}, {which}");
                let pairs: Vec<String> = decode[..n]
                    .iter()
                    .map(|(low, high)| format!("{low} {high}"))
                    .collect();
                let keys = if *which == "absent" {
                    format!("/ColorSpace {space}")
                } else {
                    format!("/ColorSpace {space} /Decode [{}]", pairs.join(" "))
                };
                let file = page(
                    &format!("{keys} /Filter /DCTDecode"),
                    &flat_jpeg(&dcs[..n], 8, flag),
                );
                let samples = listed(&file);
                let twin = page(&keys, &samples.repeat(64));
                assert_eq!(
                    render(&file, PixelFormat::Rgb8).data,
                    render(&twin, PixelFormat::Rgb8).data,
                    "{what}"
                );

                // The same frame at twelve bits, its sixteen-bit light worked
                // here from its own samples by 8.6.4's device conversions and
                // held as `docs/design/sixteen-bit.md` holds it: to the byte
                // an 8-bit render draws, which is the narrowed sample's.
                let deep = flat_jpeg(&dcs.map(|dc| dc * 16)[..n], 12, flag);
                let wide =
                    tinker_pdf_filters::jpeg_decode_wide(&deep, 1 << 20, JpegTransform::Unstated)
                        .expect("it decodes");
                let read = |c: usize| {
                    let (low, high) = decode[c];
                    low + f64::from(wide.samples[c]) / 4095.0 * (high - low)
                };
                let light = match n {
                    1 => [read(0); 3],
                    3 => [read(0), read(1), read(2)],
                    _ => [0, 1, 2].map(|c| (1.0 - read(c)) * (1.0 - read(3))),
                };
                let file = page(&format!("{keys} /Filter /DCTDecode"), &deep);
                let drawn = render(&file, PixelFormat::Rgb16);
                let narrow = render(&file, PixelFormat::Rgb8);
                let at = 4 * drawn.stride + 4 * drawn.format.pixel_bytes();
                for (c, light) in light.into_iter().enumerate() {
                    let sample = drawn.data[at + 2 * c..at + 2 * c + 2].to_vec();
                    let sample = u32::from(u16::from_be_bytes([sample[0], sample[1]]));
                    let byte = u32::from(middle(&narrow)[c]);
                    let own = (light * 65_535.0).round() as u32;
                    assert_eq!(
                        sample,
                        own.clamp(byte << 8, (byte << 8) | 0xFF),
                        "{what}, channel {c} at twelve bits"
                    );
                }
            }
        }
    }
}

/// **A deep frame's samples keep their low bits on a 16-bit page wherever they
/// round to another byte than the one an 8-bit page draws**, in a device space and in a
/// CIE-based one: a sample of twelve bits is drawn there by its top eight, so 206 of
/// 4 095 is the byte 12 and 12.8 of 255, and at sixteen bits it is
/// `round(65 535 · 206 / 4 095)`, one of the 256 values that byte's own are.
#[test]
fn a_sample_that_rounds_to_another_byte_keeps_its_low_bits() {
    // A `/CalGray` of no gamma has its component be the light (8.6.5.2), and IEC
    // 61966-2-1 encodes that; its white reaches sRGB's through matrices whose numbers
    // are rounded, so its samples are held to within a few of 65 535.
    let encoded = |light: f64| match light <= 0.003_130_8 {
        true => 12.92 * light,
        false => 1.055 * light.powf(1.0 / 2.4) - 0.055,
    };
    let device = |level: f64| level;
    let spaces: [(&str, &dyn Fn(f64) -> f64, u16); 2] = [
        ("/DeviceGray", &device, 0),
        (
            "[/CalGray << /WhitePoint [0.9642 1 0.8249] >>]",
            &encoded,
            4,
        ),
    ];
    for (space, light, apart) in spaces {
        let mut kept = 0;
        for dc in (-1000..=1000).step_by(23) {
            let jpeg = flat_jpeg(&[dc], 12, None);
            let wide =
                tinker_pdf_filters::jpeg_decode_wide(&jpeg, 1 << 20, JpegTransform::Unstated);
            let level = f64::from(wide.expect("it decodes").samples[0]) / 4095.0;
            let file = page(&format!("/ColorSpace {space} /Filter /DCTDecode"), &jpeg);
            let (deep, narrow) = (
                render(&file, PixelFormat::Rgb16),
                render(&file, PixelFormat::Rgb8),
            );
            let at = 4 * deep.stride + 4 * deep.format.pixel_bytes();
            let sample = u16::from_be_bytes([deep.data[at], deep.data[at + 1]]);
            let byte = u16::from(middle(&narrow)[0]);
            let whole = (light(level) * 65_535.0).round() as u16;
            let own = whole.clamp(byte << 8, (byte << 8) | 0xFF);
            assert!(
                sample.abs_diff(own) <= apart,
                "{space}, a DC of {dc}: {sample} for {own}"
            );
            let nearest = (light(level) * 255.0).round() as u16;
            kept += usize::from(nearest != byte && whole >> 8 == byte);
        }
        assert!(kept > 5, "{space}: {kept}");
    }
}

/// **A lossless frame draws the samples it codes** (T.81 Annex H): of eight bits, in
/// grey and in the colour its marker says, each as it is; of fewer, the nearest of the
/// 256 levels there are; and of sixteen, its high byte on an 8-bit page and all of it
/// on a 16-bit one.
#[test]
fn a_lossless_frame_draws_the_samples_it_codes() {
    // Both ends of the range, and all over it between them.
    let samples = |precision: u8, components: usize| -> Vec<u16> {
        let top = (1u32 << precision) - 1;
        let spread = (1..).map(|at: u32| (at * 40_503 % (top + 1)) as u16);
        [0, top as u16]
            .into_iter()
            .chain(spread)
            .take(64 * components)
            .collect()
    };
    let drawn = |space: &str, jpeg: &[u8], format| {
        let bitmap = render(&page(&format!("{space} /Filter /DCTDecode"), jpeg), format);
        assert_eq!((bitmap.width, bitmap.height), (8, 8));
        bitmap.data
    };
    let narrow = PixelFormat::Rgb8;
    for (precision, components, flag, space) in [
        (8, 1, None, "/ColorSpace /DeviceGray"),
        (8, 3, Some(0), "/ColorSpace /DeviceRGB"),
        (3, 1, None, "/ColorSpace /DeviceGray"),
        (16, 1, None, "/ColorSpace /DeviceGray"),
        (16, 3, Some(0), "/ColorSpace /DeviceRGB"),
    ] {
        let coded = samples(precision, components);
        let jpeg = lossless_jpeg((8, 8), precision, &coded, flag);
        let what = format!("{precision} bits, {components}");
        let light = |of: &dyn Fn(u16) -> Vec<u8>| -> Vec<u8> {
            let pixels = coded.chunks_exact(components);
            let channels = pixels.flat_map(|pixel| (0..3).map(|c| pixel[c % components]));
            channels.flat_map(of).collect()
        };
        let top = (1u32 << precision) - 1;
        let byte = |sample: u16| match precision {
            16 => (sample >> 8) as u8,
            _ => ((u32::from(sample) * 255 + top / 2) / top) as u8,
        };
        assert_eq!(
            drawn(space, &jpeg, narrow),
            light(&|sample| vec![byte(sample)]),
            "{what}"
        );
        if precision == 16 {
            let whole = light(&|sample| sample.to_be_bytes().to_vec());
            assert_eq!(drawn(space, &jpeg, PixelFormat::Rgb16), whole, "{what}");
        }
    }
}

/// **A CMYK JPEG's samples are its ink** (8.6.4.4), Adobe's marker or none:
/// no ink is the page's white and full black its black, and `/Decode [1 0]`
/// for each component is what turns the two over.
#[test]
fn a_cmyk_jpegs_samples_are_its_ink() {
    let none = [-70, -70, -70, -70];
    let black = [-70, -70, -70, 70];
    assert_eq!(coded(&none), [0, 0, 0, 0]);
    assert_eq!(coded(&black), [0, 0, 0, 255]);
    let all = [70, 70, 70, 70];
    assert_eq!(coded(&all), [255; 4]);
    let turned = "/Decode [1 0 1 0 1 0 1 0]";
    for flag in [None, Some(0)] {
        for (dcs, decode, colour) in [
            (none, "", [255; 3]),
            (black, "", [0; 3]),
            (all, turned, [255; 3]),
            (none, turned, [0; 3]),
        ] {
            let file = page(
                &format!("/ColorSpace /DeviceCMYK {decode} /Filter /DCTDecode"),
                &flat_jpeg(&dcs, 8, flag),
            );
            assert_eq!(
                middle(&render(&file, PixelFormat::Rgb8)),
                colour,
                "marked {flag:?}, {dcs:?} {decode}"
            );
        }
    }
}

/// **A JPEG file of Adobe's CMYK, placed as an image, draws its ink**
/// (ISO/IEC 10918-6, 6.5.3): its samples are the ink's complement, which the
/// image's `/Decode` says, where a file of four components without the marker
/// holds the ink itself and takes none; the image's file hands the bytes back
/// and names what they do not say.
#[test]
fn an_adobe_cmyk_file_draws_its_ink() {
    let dcs = [-14, -19, 36, -25];
    let levels = coded(&dcs);
    let rgb = from_ycc(&levels);
    // What each file's four values are once its own transform is undone, and
    // whether they are the ink or its complement.
    for (flag, samples, complemented) in [
        (None, levels.clone(), false),
        (Some(0), levels.clone(), true),
        (
            Some(2),
            [&rgb.map(|v| 255 - v)[..], &levels[3..]].concat(),
            true,
        ),
    ] {
        let jpeg = flat_jpeg(&dcs, 8, flag);
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(b"Im0", &ImageData::Jpeg(&jpeg)));
        builder.add_page(8.0, 8.0, |page| {
            page.image(b"Im0", 0.0, 0.0, 8.0, 8.0);
        });
        let bytes = builder.finish();
        written_support::authored("a JPEG of four components", &bytes);

        let ink: Vec<u8> = samples
            .iter()
            .map(|&v| if complemented { 255 - v } else { v })
            .collect();
        let twin = page("/ColorSpace /DeviceCMYK", &ink.repeat(64));
        assert_eq!(
            render(&bytes, PixelFormat::Rgb8).data,
            render(&twin, PixelFormat::Rgb8).data,
            "marked {flag:?}"
        );

        let doc = Document::open(bytes).expect("it opens");
        let first = doc.page(0).expect("a page");
        let decode = if complemented {
            vec![(1.0, 0.0); 4]
        } else {
            Vec::new()
        };
        assert_eq!(first.images()[0].decode, decode, "marked {flag:?}");
        let file = first.image_file(0).expect("the JPEG");
        assert!(file.bytes == jpeg, "marked {flag:?}: byte for byte");
        assert!(
            file.not_carried.is_empty(),
            "marked {flag:?}: the file says what the image does: {:?}",
            file.not_carried
        );

        // The other reading of the same bytes is one the file does not carry.
        let other = if complemented {
            ""
        } else {
            "/Decode [1 0 1 0 1 0 1 0]"
        };
        let file = page(
            &format!("/ColorSpace /DeviceCMYK {other} /Filter /DCTDecode"),
            &jpeg,
        );
        let doc = Document::open(file).expect("it opens");
        let file = doc.page(0).expect("a page").image_file(0);
        assert_eq!(
            file.expect("the JPEG").not_carried,
            [NotCarried::Decode],
            "marked {flag:?}"
        );
    }
}
