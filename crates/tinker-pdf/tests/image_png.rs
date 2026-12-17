//! `Page::image_file` for an image no codec coded: a PNG of its samples at
//! their own depth (`docs/design/image-files.md`, FT-29.6).
//!
//! Every fixture is a hand-written image XObject whose samples the test chose,
//! and every PNG is read back here — its chunks through this engine's chunk
//! walk, its rows through 7.4.4.4's PNG predictor, which is ISO/IEC 15948's
//! 9.2 — at its own depth, so "the samples come back exactly" is a comparison
//! against bytes the test handed over (ruling 13).

use tinker_pdf::{Document, ImageFile, ImageFileKind, ImageFileRefusal, NotCarried, PageImage};
use tinker_pdf_filters::{png_decode, png_scan, Limits, PngScan, PngTransparency};

/// A stream object `num` of `entries` holding `data`.
fn object(num: u32, entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{num} 0 obj\n<< {entries} /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out
}

/// A one-page document drawing the image XObject `/Im0` — `keys` beside its
/// `/Subtype`, `data` its samples — with `extra` objects after it, numbered
/// from 6.
fn page(keys: &str, data: &[u8], extra: &[u8]) -> Vec<u8> {
    let content = b"q 10 0 0 10 0 0 cm /Im0 Do Q";
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n");
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
    out.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]\n\
          /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    out.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    out.extend_from_slice(content);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out.extend(object(
        5,
        &format!("/Type /XObject /Subtype /Image {keys}"),
        data,
    ));
    out.extend_from_slice(extra);
    out.extend_from_slice(b"trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n");
    out
}

/// The one image page 0 of `pdf` lists, and its file.
#[track_caller]
fn listed(pdf: Vec<u8>) -> (PageImage, Result<ImageFile, ImageFileRefusal>) {
    let document = Document::open(pdf).expect("it opens");
    let page = document.page(0).expect("a page");
    let images = page.images();
    assert_eq!(images.len(), 1, "{images:#?}");
    let image = images[0].clone();
    assert_eq!(image.refused, None);
    (image, page.image_file(0))
}

/// `count` bytes of a fixed pseudo-random sequence starting from `seed`.
fn bytes(seed: u32, count: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..count)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect()
}

/// A PNG read back at its own depth: its chunks, and its rows unfiltered —
/// each row's bytes as 7.2 lays them out, which for a PDF image's samples is
/// 8.9.3's layout too.
#[track_caller]
fn read_back(file: &[u8]) -> (PngScan, Vec<u8>) {
    let scan = png_scan(file).expect("a PNG");
    assert!(scan.warnings.is_empty(), "{:?}", scan.warnings);
    let header = scan.header;
    let channels = match header.colour_type {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    };
    // 7.4.4.4's predictors 10 to 15 are ISO/IEC 15948 9.2's filters.
    let rows = tinker_pdf_filters::flate_decode(
        &scan.idat,
        &Limits::new(1 << 24),
        Some(&tinker_pdf_filters::PredictorParams {
            predictor: 15,
            colors: channels,
            bits_per_component: u32::from(header.bit_depth),
            columns: header.width,
        }),
    )
    .expect("the rows inflate");
    assert!(rows.complete, "the rows are whole");
    // And this engine's own decoder takes the file with no leniency.
    let decoded = png_decode(file, &Limits::new(1 << 24)).expect("it decodes");
    assert!(decoded.complete && decoded.warnings.is_empty());
    (scan, rows.data)
}

/// The file an image is handed back as, a PNG.
#[track_caller]
fn png_of(pdf: Vec<u8>, what: &str) -> (PageImage, ImageFile, PngScan, Vec<u8>) {
    let (image, file) = listed(pdf);
    assert!(image.warnings.is_empty(), "{what}: {:?}", image.warnings);
    let file = file.unwrap_or_else(|why| panic!("{what}: {why:?}"));
    assert_eq!(file.kind, ImageFileKind::Png, "{what}");
    assert_eq!(file.kind.extension(), "png");
    let (scan, rows) = read_back(&file.bytes);
    (image, file, scan, rows)
}

/// **Samples leave as a PNG at their own depth** (FT-29.6): grey at 1, 2, 4,
/// 8 and 16 bits, thirteen samples wide so that a row below eight bits ends
/// inside a byte; RGB at 8 and 16 bits; an indexed image over RGB, its
/// palette the `PLTE`; an ICC-based one, its profile the `iCCP`; and an RGB
/// and a grey image with a soft mask of their size and depth, its samples
/// the alpha — each PNG, read back at its own depth, holds the image's
/// samples, palette, alpha and profile exactly, nothing converted and
/// nothing named. A CMYK and a `DeviceN` image are refused by name.
#[test]
fn samples_leave_as_png_at_their_own_depth() {
    let (width, height) = (13u32, 5u32);
    let row = |channels: u32, bits: u32| ((width * channels * bits).div_ceil(8)) as usize;

    for bits in [1u8, 2, 4, 8, 16] {
        let what = format!("grey at {bits} bits");
        let samples = bytes(u32::from(bits), row(1, u32::from(bits)) * height as usize);
        let (image, file, scan, rows) = png_of(
            page(
                &format!(
                    "/Width {width} /Height {height} /ColorSpace /DeviceGray \
                     /BitsPerComponent {bits}"
                ),
                &samples,
                b"",
            ),
            &what,
        );
        assert_eq!(image.samples, samples, "{what}: listed as written");
        assert_eq!(
            (scan.header.colour_type, scan.header.bit_depth),
            (0, bits),
            "{what}"
        );
        assert_eq!(
            (scan.header.width, scan.header.height),
            (width, height),
            "{what}"
        );
        assert_eq!(rows, samples, "{what}: the samples");
        assert!(scan.palette.is_empty() && scan.transparency.is_none() && scan.profile.is_none());
        assert!(
            file.not_carried.is_empty(),
            "{what}: {:?}",
            file.not_carried
        );
    }

    for bits in [8u8, 16] {
        let what = format!("RGB at {bits} bits");
        let samples = bytes(
            100 + u32::from(bits),
            row(3, u32::from(bits)) * height as usize,
        );
        let (_, file, scan, rows) = png_of(
            page(
                &format!(
                    "/Width {width} /Height {height} /ColorSpace /DeviceRGB \
                     /BitsPerComponent {bits}"
                ),
                &samples,
                b"",
            ),
            &what,
        );
        assert_eq!(
            (scan.header.colour_type, scan.header.bit_depth),
            (2, bits),
            "{what}"
        );
        assert_eq!(rows, samples, "{what}: the samples");
        assert!(
            file.not_carried.is_empty(),
            "{what}: {:?}",
            file.not_carried
        );
    }

    // An indexed image: two bits an index into four RGB entries.
    let lookup = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 40, 50, 60];
    let indices: Vec<u8> = bytes(7, row(1, 2) * height as usize);
    let (_, file, scan, rows) = png_of(
        page(
            &format!(
                "/Width {width} /Height {height} /BitsPerComponent 2 \
                 /ColorSpace [/Indexed /DeviceRGB 3 <{}>]",
                hex(&lookup)
            ),
            &indices,
            b"",
        ),
        "an indexed image",
    );
    assert_eq!(
        (scan.header.colour_type, scan.header.bit_depth),
        (3, 2),
        "indexed at its depth"
    );
    assert_eq!(rows, indices, "the indices");
    assert_eq!(scan.palette, lookup, "the lookup table is the palette");
    assert!(file.not_carried.is_empty(), "{:?}", file.not_carried);

    // An ICC-based image: its profile carried as `iCCP`.
    let profile = tinker_pdf::SRGB_PROFILE;
    let samples = bytes(9, row(3, 8) * height as usize);
    let (_, file, scan, rows) = png_of(
        page(
            &format!(
                "/Width {width} /Height {height} /BitsPerComponent 8 \
                 /ColorSpace [/ICCBased 6 0 R]"
            ),
            &samples,
            &object(6, "/N 3", profile),
        ),
        "an ICC-based image",
    );
    assert_eq!((scan.header.colour_type, scan.header.bit_depth), (2, 8));
    assert_eq!(rows, samples, "the samples");
    let carried = scan
        .profile
        .as_ref()
        .and_then(|iccp| iccp.inflate(&Limits::new(1 << 24)))
        .expect("an iCCP chunk");
    assert_eq!(carried, profile, "the profile byte for byte");
    assert!(file.not_carried.is_empty(), "{:?}", file.not_carried);

    // A soft mask of the image's size and depth: its samples the alpha.
    for (what, space, channels, bits, colour_type) in [
        (
            "an RGB image with a soft mask",
            "/DeviceRGB",
            3usize,
            8u8,
            6u8,
        ),
        ("a grey image with a soft mask", "/DeviceGray", 1, 16, 4),
    ] {
        let size = usize::from(bits / 8);
        let colour = bytes(11, width as usize * channels * size * height as usize);
        let opacity = bytes(13, width as usize * size * height as usize);
        let (image, file, scan, rows) = png_of(
            page(
                &format!(
                    "/Width {width} /Height {height} /ColorSpace {space} \
                     /BitsPerComponent {bits} /SMask 6 0 R"
                ),
                &colour,
                &object(
                    6,
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                         /ColorSpace /DeviceGray /BitsPerComponent {bits}"
                    ),
                    &opacity,
                ),
            ),
            what,
        );
        assert_eq!(
            image.soft_mask.as_ref().map(|soft| soft.samples.clone()),
            Some(opacity.clone())
        );
        assert_eq!(
            (scan.header.colour_type, scan.header.bit_depth),
            (colour_type, bits),
            "{what}"
        );
        let pixel = (channels + 1) * size;
        let (mut colours, mut alpha) = (Vec::new(), Vec::new());
        for at in (0..rows.len()).step_by(pixel) {
            colours.extend_from_slice(&rows[at..at + channels * size]);
            alpha.extend_from_slice(&rows[at + channels * size..at + pixel]);
        }
        assert_eq!(colours, colour, "{what}: the samples");
        assert_eq!(alpha, opacity, "{what}: the soft mask's samples as alpha");
        assert!(
            file.not_carried.is_empty(),
            "{what}: {:?}",
            file.not_carried
        );
    }

    // A space a PNG holds no unconverted form of.
    for (keys, data, family) in [
        (
            "/ColorSpace /DeviceCMYK /BitsPerComponent 8",
            bytes(15, 4 * width as usize * height as usize),
            "DeviceCMYK",
        ),
        (
            "/ColorSpace [/DeviceN [/Cyan /Spot] /DeviceCMYK \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 0 0 0] /N 1 >>] \
             /BitsPerComponent 8",
            bytes(17, 2 * width as usize * height as usize),
            "DeviceN",
        ),
    ] {
        let (_, file) = listed(page(
            &format!("/Width {width} /Height {height} {keys}"),
            &data,
            b"",
        ));
        assert_eq!(
            file,
            Err(ImageFileRefusal::Space(family.to_string())),
            "{family} is refused by name"
        );
    }
}

/// **What a PNG cannot carry is named, and what it can is written**: RGB
/// below eight bits widened to eight exactly; a grey palette's entries as
/// equal triples, and its profile named, since an indexed PNG's is an RGB
/// one; a colour key that says one thing as `tRNS` — a palette's
/// alphas, a grey level, a colour widened with its samples — and a range of
/// colours named; a soft mask of another size, or with a `/Matte`, named; a
/// calibration and a `/Decode` named; an image mask a one-bit grey PNG of its
/// samples with its paint named; `Lab`, `Separation` and an `/Indexed` space
/// over CMYK refused by their families' names; and samples fewer than the
/// geometry asks for refused by the encoder's reason.
#[test]
fn what_a_png_cannot_carry_is_named() {
    let (width, height) = (5u32, 3u32);

    // RGB at 4 bits: each sample `v · 17` at eight.
    let packed = bytes(21, (width as usize * 3 * 4).div_ceil(8) * height as usize);
    let (image, file, scan, rows) = png_of(
        page(
            &format!(
                "/Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 4 \
                 /Mask [3 3 5 5 7 7]"
            ),
            &packed,
            b"",
        ),
        "RGB at 4 bits",
    );
    assert_eq!((scan.header.colour_type, scan.header.bit_depth), (2, 8));
    let row_bytes = (width as usize * 3 * 4).div_ceil(8);
    let mut widened = Vec::new();
    for row in image.samples.chunks(row_bytes) {
        for index in 0..width as usize * 3 {
            let byte = row[index / 2];
            let nibble = if index % 2 == 0 { byte >> 4 } else { byte & 15 };
            widened.push(nibble * 17);
        }
    }
    assert_eq!(rows, widened, "each sample widened exactly");
    assert_eq!(
        scan.transparency,
        Some(PngTransparency::Rgb(3 * 17, 5 * 17, 7 * 17)),
        "a colour key of one colour, widened with the samples"
    );
    assert!(file.not_carried.is_empty(), "{:?}", file.not_carried);

    // A grey palette, and a colour key over its indices.
    let indices = [0u8, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2];
    let (_, file, scan, rows) = png_of(
        page(
            &format!(
                "/Width {width} /Height {height} /BitsPerComponent 8 \
                 /ColorSpace [/Indexed /DeviceGray 3 <00557FFF>] /Mask [1 2]"
            ),
            &indices,
            b"",
        ),
        "a grey palette",
    );
    assert_eq!((scan.header.colour_type, scan.header.bit_depth), (3, 8));
    assert_eq!(rows, indices);
    assert_eq!(
        scan.palette,
        [0, 0, 0, 0x55, 0x55, 0x55, 0x7F, 0x7F, 0x7F, 0xFF, 0xFF, 0xFF],
        "a grey base's entries as equal triples"
    );
    assert_eq!(
        scan.transparency,
        Some(PngTransparency::Palette(vec![255, 0, 0, 255])),
        "the key's indices clear, the rest opaque"
    );
    assert!(file.not_carried.is_empty(), "{:?}", file.not_carried);

    // 11.3.3.3: an indexed PNG's profile is an RGB one, so a grey base's is
    // named rather than written.
    let (_, file, scan, rows) = png_of(
        page(
            &format!(
                "/Width {width} /Height {height} /BitsPerComponent 8 \
                 /ColorSpace [/Indexed [/ICCBased 6 0 R] 3 <00557FFF>]"
            ),
            &indices,
            &object(6, "/N 1", b"a grey profile's bytes"),
        ),
        "a palette over a grey profile",
    );
    assert_eq!((scan.header.colour_type, scan.header.bit_depth), (3, 8));
    assert_eq!(rows, indices);
    assert!(scan.profile.is_none(), "no grey profile on an indexed PNG");
    assert_eq!(file.not_carried, [NotCarried::ColorSpace]);

    // Grey, with each of the rest in turn.
    let grey = bytes(23, (width * height) as usize);
    let small_mask = object(
        6,
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
         /BitsPerComponent 8",
        &[1, 2, 3, 4],
    );
    let matte_mask = object(
        6,
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /ColorSpace /DeviceGray /BitsPerComponent 8 /Matte [0]"
        ),
        &grey,
    );
    for (keys, extra, expected, transparency) in [
        (
            "/ColorSpace /DeviceGray /Mask [9 9]",
            &[][..],
            &[][..],
            Some(PngTransparency::Grey(9)),
        ),
        (
            "/ColorSpace /DeviceGray /Mask [9 12]",
            &[],
            &[NotCarried::Mask],
            None,
        ),
        (
            "/ColorSpace /DeviceGray /SMask 6 0 R",
            small_mask.as_slice(),
            &[NotCarried::SoftMask],
            None,
        ),
        (
            "/ColorSpace /DeviceGray /SMask 6 0 R",
            matte_mask.as_slice(),
            &[NotCarried::SoftMask, NotCarried::Matte],
            None,
        ),
        (
            "/ColorSpace [/CalGray << /WhitePoint [0.9505 1 1.089] /Gamma 2.2 >>]",
            &[],
            &[NotCarried::Calibration],
            None,
        ),
        (
            "/ColorSpace /DeviceGray /Decode [1 0]",
            &[],
            &[NotCarried::Decode],
            None,
        ),
    ] {
        let (_, file, scan, rows) = png_of(
            page(
                &format!("/Width {width} /Height {height} /BitsPerComponent 8 {keys}"),
                &grey,
                extra,
            ),
            keys,
        );
        assert_eq!(
            (scan.header.colour_type, scan.header.bit_depth),
            (0, 8),
            "{keys}"
        );
        assert_eq!(rows, grey, "{keys}");
        assert_eq!(file.not_carried, expected, "{keys}");
        assert_eq!(scan.transparency, transparency, "{keys}");
    }

    // An image mask: its bits, its paint the page's.
    let bits = [0b1010_1000u8, 0b0101_0000, 0b1111_1000];
    let (_, file, scan, rows) = png_of(
        page(
            &format!("/Width {width} /Height {height} /ImageMask true"),
            &bits,
            b"",
        ),
        "an image mask",
    );
    assert_eq!((scan.header.colour_type, scan.header.bit_depth), (0, 1));
    assert_eq!(rows, bits);
    assert_eq!(file.not_carried, [NotCarried::StencilPaint]);

    // Refusals.
    for (keys, data, family) in [
        (
            "/ColorSpace [/Lab << /WhitePoint [0.9505 1 1.089] >>] /BitsPerComponent 8",
            bytes(25, 3 * (width * height) as usize),
            "Lab",
        ),
        (
            "/ColorSpace [/Separation /Spot /DeviceRGB << /FunctionType 2 /Domain [0 1] \
             /C0 [1 1 1] /C1 [1 0 0] /N 1 >>] /BitsPerComponent 8",
            grey.clone(),
            "Separation",
        ),
        (
            "/ColorSpace [/Indexed /DeviceCMYK 1 <00000000FFFFFFFF>] /BitsPerComponent 8",
            vec![0; (width * height) as usize],
            "DeviceCMYK",
        ),
    ] {
        let (_, file) = listed(page(
            &format!("/Width {width} /Height {height} {keys}"),
            &data,
            b"",
        ));
        assert_eq!(
            file,
            Err(ImageFileRefusal::Space(family.to_string())),
            "{keys}"
        );
    }
    let (image, file) = listed(page(
        &format!("/Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8"),
        &grey[..7],
        b"",
    ));
    assert_eq!(
        image.samples.len(),
        7,
        "the listing keeps what the stream gave"
    );
    assert!(
        matches!(&file, Err(ImageFileRefusal::Png(why)) if why.contains("7 bytes")),
        "{file:?}"
    );
}

/// `data` in hexadecimal.
fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02X}")).collect()
}
