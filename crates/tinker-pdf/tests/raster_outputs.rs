//! **Raster outputs** (FO-01): every Netpbm member a bitmap is written as,
//! read back through the family's own reader (`tinker_pdf_filters::netpbm_decode`,
//! FI-05.1's), its samples the bitmap's and its header the format
//! description's minimal subset.
//!
//! The samples are compared with what the bitmap holds — its bytes where the
//! member holds its layout, and `Bitmap::converted`'s re-expression where the
//! member holds another — and the halftone of PBM and the inkmap with this
//! file's own transcription of the two screens a 1-bit render documents: the
//! 16 × 16 dispersed-dot matrix and Floyd–Steinberg in integers. Each page is
//! drawn in every format a page comes back in, opaque, transparent and
//! premultiplied, so a straightened, a reordered and a converted pixel each
//! reach every member.

mod written_support;

use tinker_pdf::{
    Bitmap, BitmapSpace, Document, IccDestination, NetpbmKind, PixelFormat, RenderOptions,
    Screening, Spots,
};
use tinker_pdf_filters::{netpbm_decode, Limits, NetpbmColour, NetpbmFormat, NetpbmImage};

mod icc_support;
mod region_support;
mod render_support;
use region_support::{image_page, shading_page, text_page, transparency_page, Shape};

// ---- the pages ---------------------------------------------------------------

/// Text, a shading, an image and transparency groups: four ways a pixel is
/// made, each with partial coverage, and, transparent, partial alpha.
fn pages() -> Vec<(&'static str, Document)> {
    [
        ("text", text_page(Shape::PLAIN)),
        ("shading", shading_page(Shape::PLAIN)),
        ("image", image_page(Shape::PLAIN)),
        ("transparency", transparency_page(Shape::PLAIN)),
    ]
    .into_iter()
    .map(|(name, bytes)| (name, Document::open(bytes).expect("the page opens")))
    .collect()
}

/// Every format a page comes back in: the six light formats and ink, each at
/// eight bits and at sixteen.
const PAGE_FORMATS: [PixelFormat; 14] = [
    PixelFormat::Gray8,
    PixelFormat::GrayA8,
    PixelFormat::Rgb8,
    PixelFormat::Rgba8,
    PixelFormat::Bgr8,
    PixelFormat::Bgra8,
    PixelFormat::CmykA8,
    PixelFormat::Gray16,
    PixelFormat::GrayA16,
    PixelFormat::Rgb16,
    PixelFormat::Rgba16,
    PixelFormat::Bgr16,
    PixelFormat::Bgra16,
    PixelFormat::CmykA16,
];

/// A page drawn in `format`: opaque, transparent, and transparent and
/// premultiplied; ink asked for by name with `allow_cmyk`.
fn variants(format: PixelFormat) -> [RenderOptions; 3] {
    let base = RenderOptions {
        format,
        allow_cmyk: format.narrow() == PixelFormat::CmykA8,
        ..RenderOptions::default()
    };
    [
        base.clone(),
        RenderOptions {
            transparent: true,
            ..base.clone()
        },
        RenderOptions {
            transparent: true,
            premultiplied: true,
            ..base
        },
    ]
}

const SCREENINGS: [Screening; 3] = [
    Screening::OrderedDither,
    Screening::ErrorDiffusion,
    Screening::Halftones,
];

/// Every member, each halftoned member by each screening.
fn kinds() -> Vec<NetpbmKind> {
    let mut out = vec![NetpbmKind::Pgm, NetpbmKind::Ppm, NetpbmKind::Pam];
    for screening in SCREENINGS {
        out.push(NetpbmKind::Pbm(screening));
        out.push(NetpbmKind::Pkm(screening));
    }
    out
}

// ---- the reader and the header ------------------------------------------------

/// The file read back through the family's reader: whole, nothing tolerated.
#[track_caller]
fn read(file: &[u8], what: &str) -> NetpbmImage {
    let image = netpbm_decode(file, &Limits::new(1 << 26))
        .unwrap_or_else(|e| panic!("{what}: the reader refused the file: {e}"));
    assert!(image.complete, "{what}: read back short");
    assert!(
        image.warnings.is_empty(),
        "{what}: read back with {:?}",
        image.warnings
    );
    assert_eq!(image.bits_per_component, 8, "{what}");
    image
}

/// The header a member's file opens with: the description's minimal subset
/// for `P4`, `P5` and `P6` — the magic number and a newline, the width and
/// the height separated by a space and a newline, the maxval and a newline —
/// and a PAM's lines in the description's order.
fn header(kind: NetpbmKind, width: u32, height: u32, pam: Option<(u32, &str)>) -> String {
    match kind {
        NetpbmKind::Pbm(_) => format!("P4\n{width} {height}\n"),
        NetpbmKind::Pgm => format!("P5\n{width} {height}\n255\n"),
        NetpbmKind::Ppm => format!("P6\n{width} {height}\n255\n"),
        NetpbmKind::Pkm(_) => format!(
            "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 1\nTUPLTYPE CMYK\nENDHDR\n"
        ),
        _ => {
            let (depth, tuple) = pam.expect("a PAM's depth and tuple type");
            format!(
                "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL 255\n\
                 TUPLTYPE {tuple}\nENDHDR\n"
            )
        }
    }
}

/// The header holds, and the raster after it is exactly the rows.
#[track_caller]
fn holds_its_header(file: &[u8], header: &str, row_bytes: usize, height: u32, what: &str) {
    assert_eq!(
        file.get(..header.len()),
        Some(header.as_bytes()),
        "{what}: the header is not the description's: {:?}",
        String::from_utf8_lossy(file.get(..header.len().min(file.len())).unwrap_or(&[]))
    );
    assert_eq!(
        file.len(),
        header.len() + row_bytes * height as usize,
        "{what}: the header, then every row, and nothing else"
    );
}

// ---- the samples, worked out here ----------------------------------------------

/// A bitmap's rows packed, a byte a sample: what the member holds where its
/// layout is the bitmap's own.
fn packed(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * bitmap.components();
    let mut out = Vec::new();
    for y in 0..bitmap.height as usize {
        out.extend_from_slice(&bitmap.data[y * bitmap.stride..y * bitmap.stride + row]);
    }
    out
}

/// `bitmap` in `format`, straight: `Bitmap::converted`, the re-expression the
/// writer documents.
fn re_expressed(bitmap: &Bitmap, format: PixelFormat) -> Vec<u8> {
    packed(&bitmap.converted(format, false).expect("a picture converts"))
}

/// `B₁₆(i, j)`, the dispersed-dot matrix: `B₁ = [0 2; 3 1]` and
/// `B₂ₙ = [4Bₙ 4Bₙ+2; 4Bₙ+3 4Bₙ+1]`, `i` from `x` and `j` from `y`.
fn dispersed(i: usize, j: usize, side: usize) -> u32 {
    if side == 1 {
        return 0;
    }
    let half = side / 2;
    let quadrant = match (i / half, j / half) {
        (0, 0) => 0,
        (0, _) => 2,
        (_, 0) => 3,
        _ => 1,
    };
    4 * dispersed(i % half, j % half, half) + quadrant
}

/// A plane of grey, `width` a row, halftoned as a 1-bit render documents:
/// the default screen from the top-left pixel, black where `257 g` is below
/// `257 min(B + 1, 255)`; or Floyd–Steinberg from the first row in
/// sixteenths, white where the total reaches `16 × 128`, the shares
/// `(7E) div 16`, `(3E) div 16` and `(5E) div 16` and the rest below-right,
/// those off the page dropped. One `bool` a pixel, black `true`.
fn halftoned(grey: &[u8], width: usize, screening: Screening) -> Vec<bool> {
    let height = grey.len() / width;
    match screening {
        Screening::ErrorDiffusion => {
            let mut black = vec![false; grey.len()];
            let mut carried = vec![0i32; width];
            for y in 0..height {
                let mut current = std::mem::replace(&mut carried, vec![0; width]);
                for x in 0..width {
                    let total = 16 * i32::from(grey[y * width + x]) + current[x];
                    let white = total >= 16 * 128;
                    black[y * width + x] = !white;
                    let error = total - 16 * if white { 255 } else { 0 };
                    let right = (7 * error).div_euclid(16);
                    let below_left = (3 * error).div_euclid(16);
                    let below = (5 * error).div_euclid(16);
                    if x + 1 < width {
                        current[x + 1] += right;
                        carried[x + 1] += error - right - below_left - below;
                    }
                    if x > 0 {
                        carried[x - 1] += below_left;
                    }
                    carried[x] += below;
                }
            }
            black
        }
        _ => grey
            .iter()
            .enumerate()
            .map(|(at, &g)| {
                let (x, y) = (at % width, at / width);
                let threshold = 257 * (dispersed(x % 16, y % 16, 16) + 1).min(255);
                257 * u32::from(g) < threshold
            })
            .collect(),
    }
}

/// What the reader hands back for a PBM: grey, `0` black and `255` white.
fn as_pbm(black: &[bool]) -> Vec<u8> {
    black.iter().map(|&b| if b { 0 } else { 255 }).collect()
}

/// What the reader hands back for an inkmap of `ink` (`CmykA8`, five bytes a
/// pixel): each plane's grey `255 − ink` halftoned, ink `255` where it
/// screens black.
fn as_pkm(ink: &[u8], width: usize, screening: Screening) -> Vec<u8> {
    let pixels = ink.len() / 5;
    let planes: Vec<Vec<bool>> = (0..4)
        .map(|plane| {
            let grey: Vec<u8> = (0..pixels).map(|p| 255 - ink[p * 5 + plane]).collect();
            halftoned(&grey, width, screening)
        })
        .collect();
    let mut out = Vec::with_capacity(pixels * 4);
    for p in 0..pixels {
        for plane in &planes {
            out.push(if plane[p] { 255 } else { 0 });
        }
    }
    out
}

/// The member `kind` of a bitmap of `format` holds: its layout's PAM tuple
/// type and depth, and the format its samples are re-expressed in.
fn pam_of(format: PixelFormat) -> (u32, &'static str, NetpbmColour, PixelFormat) {
    match format.narrow() {
        PixelFormat::Gray8 => (1, "GRAYSCALE", NetpbmColour::Grey, PixelFormat::Gray8),
        PixelFormat::GrayA8 => (
            2,
            "GRAYSCALE_ALPHA",
            NetpbmColour::GreyAlpha,
            PixelFormat::GrayA8,
        ),
        PixelFormat::Rgb8 | PixelFormat::Bgr8 => (3, "RGB", NetpbmColour::Rgb, PixelFormat::Rgb8),
        PixelFormat::CmykA8 => (
            5,
            "CMYK_ALPHA",
            NetpbmColour::CmykAlpha,
            PixelFormat::CmykA8,
        ),
        _ => (4, "RGB_ALPHA", NetpbmColour::Rgba, PixelFormat::Rgba8),
    }
}

/// Writes `bitmap` as `kind`, reads it back and holds its header, its
/// member and colour, and its samples to the bitmap's.
#[track_caller]
fn holds(bitmap: &Bitmap, kind: NetpbmKind, what: &str) {
    let what = format!("{what} as {kind:?}");
    let file = bitmap
        .to_netpbm(kind)
        .unwrap_or_else(|| panic!("{what}: a rendered page is a picture"));
    let image = read(&file, &what);
    let (width, height) = (bitmap.width, bitmap.height);
    assert_eq!((image.width, image.height), (width, height), "{what}");
    let w = width as usize;
    match kind {
        NetpbmKind::Pgm => {
            holds_its_header(&file, &header(kind, width, height, None), w, height, &what);
            assert_eq!(
                (image.format, image.colour, image.maxval),
                (NetpbmFormat::Pgm, NetpbmColour::Grey, Some(255)),
                "{what}"
            );
            assert_eq!(
                image.data,
                re_expressed(bitmap, PixelFormat::Gray8),
                "{what}"
            );
        }
        NetpbmKind::Ppm => {
            holds_its_header(
                &file,
                &header(kind, width, height, None),
                w * 3,
                height,
                &what,
            );
            assert_eq!(
                (image.format, image.colour, image.maxval),
                (NetpbmFormat::Ppm, NetpbmColour::Rgb, Some(255)),
                "{what}"
            );
            assert_eq!(
                image.data,
                re_expressed(bitmap, PixelFormat::Rgb8),
                "{what}"
            );
        }
        NetpbmKind::Pam => {
            let (depth, tuple, colour, format) = pam_of(bitmap.format);
            holds_its_header(
                &file,
                &header(kind, width, height, Some((depth, tuple))),
                w * depth as usize,
                height,
                &what,
            );
            assert_eq!(
                (image.format, image.colour, image.maxval),
                (NetpbmFormat::Pam, colour, Some(255)),
                "{what}"
            );
            assert_eq!(image.data, re_expressed(bitmap, format), "{what}");
        }
        NetpbmKind::Pbm(screening) => {
            holds_its_header(
                &file,
                &header(kind, width, height, None),
                w.div_ceil(8),
                height,
                &what,
            );
            assert_eq!(
                (image.format, image.colour, image.maxval),
                (NetpbmFormat::Pbm, NetpbmColour::Grey, Some(1)),
                "{what}"
            );
            let grey = re_expressed(bitmap, PixelFormat::Gray8);
            assert_eq!(
                image.data,
                as_pbm(&halftoned(&grey, w, screening)),
                "{what}"
            );
        }
        NetpbmKind::Pkm(screening) => {
            holds_its_header(
                &file,
                &header(kind, width, height, None),
                w * 4,
                height,
                &what,
            );
            assert_eq!(
                (image.format, image.colour, image.maxval),
                (NetpbmFormat::Pam, NetpbmColour::Cmyk, Some(1)),
                "{what}"
            );
            let ink = re_expressed(bitmap, PixelFormat::CmykA8);
            assert_eq!(image.data, as_pkm(&ink, w, screening), "{what}");
        }
        _ => panic!("{what}: a member this file does not know"),
    }
}

// ---- the exit ------------------------------------------------------------------

/// **FO-01's exit: each file's samples are the bitmap's and its header holds
/// to the format description**, for every member and every screening, over
/// four pages drawn in every format a page comes back in, opaque,
/// transparent and premultiplied, each file read back through the family's
/// reader. A sixteen-bit render's file is the 8-bit render's, byte for byte:
/// its top bytes are that render's bytes, and the writer writes them.
#[test]
fn each_file_is_the_bitmaps_samples_under_the_descriptions_header() {
    let mut files = 0usize;
    for (name, document) in pages() {
        let page = document.page(0).expect("a page");
        for format in PAGE_FORMATS {
            for options in variants(format) {
                let bitmap = page.render(&options);
                assert_eq!(bitmap.format, format, "{name}: asked for {format:?}");
                let what = format!(
                    "{name} in {format:?}{}{}",
                    if options.transparent {
                        ", transparent"
                    } else {
                        ""
                    },
                    if options.premultiplied {
                        ", premultiplied"
                    } else {
                        ""
                    }
                );
                if format.is_wide() {
                    let narrow = page.render(&RenderOptions {
                        format: format.narrow(),
                        ..options.clone()
                    });
                    for kind in kinds() {
                        assert_eq!(
                            bitmap.to_netpbm(kind),
                            narrow.to_netpbm(kind),
                            "{what} as {kind:?}: not the 8-bit render's file"
                        );
                        files += 1;
                    }
                    continue;
                }
                for kind in kinds() {
                    holds(&bitmap, kind, &what);
                    files += 1;
                }
            }
        }
    }
    println!("raster-outputs: RAN {files} Netpbm files, each read back as the bitmap");
}

/// A `LabA8` bitmap, which no render hands back and a caller converts to,
/// is written as the light `to_png` writes for it: its PAM is `RGB_ALPHA`.
#[test]
fn a_lab_bitmap_is_written_as_its_light() {
    let document = Document::open(transparency_page(Shape::PLAIN)).expect("the page opens");
    let page = document.page(0).expect("a page");
    let lab = page
        .render(&RenderOptions {
            format: PixelFormat::Rgba8,
            transparent: true,
            ..RenderOptions::default()
        })
        .converted(PixelFormat::LabA8, false)
        .expect("a picture");
    for kind in kinds() {
        holds(&lab, kind, "the Lab bitmap");
    }
}

/// **A 1-bit page is its PBM**: each screening's bilevel page written with
/// `Bilevel::to_pbm` reads back bit for bit, a set bit the reader's black,
/// under the minimal subset's header.
#[test]
fn a_bilevel_page_is_its_pbm() {
    for (name, document) in pages() {
        let page = document.page(0).expect("a page");
        for screening in SCREENINGS {
            let bilevel = page.render_bilevel(&RenderOptions::at_dpi(150.0), screening);
            let what = format!("{name} by {screening:?}");
            let file = bilevel.to_pbm().expect("a page is a picture");
            holds_its_header(
                &file,
                &format!("P4\n{} {}\n", bilevel.width, bilevel.height),
                bilevel.stride,
                bilevel.height,
                &what,
            );
            let image = read(&file, &what);
            assert_eq!(image.format, NetpbmFormat::Pbm, "{what}");
            let mut expected = Vec::new();
            for y in 0..bilevel.height as usize {
                for x in 0..bilevel.width as usize {
                    let set = bilevel.data[y * bilevel.stride + x / 8] & (0x80 >> (x % 8)) != 0;
                    expected.push(if set { 0 } else { 255 });
                }
            }
            assert_eq!(image.data, expected, "{what}");
        }
    }
}

/// **A destination's device values** are written as they are by the members
/// whose layout is the device's, and refused by the others, which would have
/// to convert them through a profile a Netpbm file cannot carry.
#[test]
fn a_destinations_values_are_written_only_in_their_own_model() {
    let document = Document::open(shading_page(Shape::PLAIN)).expect("the page opens");
    let page = document.page(0).expect("a page");
    for (profile, family) in [
        (icc_support::grey_profile(), "grey"),
        (icc_support::rgb_profile(), "RGB"),
        (icc_support::cmyk_proof_profile(), "CMYK"),
    ] {
        let destination = IccDestination::new(&profile).expect("the profile makes a destination");
        for format in [PixelFormat::Rgb8, PixelFormat::Rgba8] {
            let bitmap = page.render(&RenderOptions {
                format,
                destination: Some(destination.clone()),
                ..RenderOptions::default()
            });
            assert!(
                matches!(bitmap.space, BitmapSpace::Device { .. }),
                "{family}: device values"
            );
            let what = format!("the {family} destination asked in {format:?}");
            for kind in kinds() {
                let own = match family {
                    "grey" => {
                        matches!(kind, NetpbmKind::Pgm | NetpbmKind::Pam | NetpbmKind::Pbm(_))
                    }
                    "RGB" => matches!(kind, NetpbmKind::Ppm | NetpbmKind::Pam),
                    _ => matches!(kind, NetpbmKind::Pam | NetpbmKind::Pkm(_)),
                };
                if own {
                    holds(&bitmap, kind, &what);
                } else {
                    assert_eq!(
                        bitmap.to_netpbm(kind),
                        None,
                        "{what} as {kind:?}: device values written as another model's"
                    );
                }
            }
        }
    }
}

/// A bitmap that is not a picture is written as no member: plates, which
/// carry tints of colorants and no light, a zero dimension, and rows the
/// buffer is short of.
#[test]
fn a_bitmap_that_is_not_a_picture_is_no_file() {
    let document = Document::open(image_page(Shape::PLAIN)).expect("the page opens");
    let page = document.page(0).expect("a page");
    let picture = page.render(&RenderOptions::default());
    let spots = Spots::new(1).expect("one spot");
    let plates = Bitmap {
        format: PixelFormat::Plates { spots },
        stride: picture.width as usize * PixelFormat::Plates { spots }.components(),
        data: vec![0; picture.width as usize * 6 * picture.height as usize],
        ..picture.clone()
    };
    let empty = Bitmap {
        width: 0,
        ..picture.clone()
    };
    let short = Bitmap {
        data: picture.data[..picture.data.len() - 1].to_vec(),
        ..picture.clone()
    };
    for kind in kinds() {
        for (bitmap, what) in [(&plates, "plates"), (&empty, "no width"), (&short, "short")] {
            assert_eq!(bitmap.to_netpbm(kind), None, "{what} as {kind:?}");
        }
    }
}
