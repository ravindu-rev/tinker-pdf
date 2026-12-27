//! Pictures wider or higher than the 14 400 units that ISO 32000-1 Annex C.2 has
//! as the most a page's side may be: each is a page within them, of units that
//! are more than a point (`/UserUnit`, 14.11.2), as large on paper as one point a
//! pixel makes it, and drawn at a cost that has a bound.

#![cfg(feature = "comics")]

mod cbz_support;
mod written_support;

use cbz_support::{grey_jpeg, rgb_png, zip, Damage, ZipFile};
use tinker_pdf::{Bitmap, Document, RenderOptions, Stats};
use tinker_pdf_filters::{jpeg_encode, JpegOptions, JpegSampling, JpegSource, JpegSourceColour};
use tinker_pdf_render::MAX_PAGE_PIXELS;
use written_support::synthesised;

/// Annex C.2: "the maximum should be 14,400 by 14,400 units".
const MOST: f64 = 14_400.0;

#[track_caller]
fn open(bytes: &[u8]) -> Document {
    synthesised(
        "an oversized picture",
        Document::open(bytes.to_vec()).expect("the picture opens"),
    )
}

/// Three samples a pixel, no column or row of which is its neighbour's.
fn picture(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| [(x % 251) as u8, (x / 251) as u8, (y * 40 + x % 3) as u8])
        .collect()
}

/// The page's own box in its own units, and how many points each of those is.
fn units(document: &Document) -> ((f64, f64), f64) {
    let page = document.page(0).expect("a page");
    let (width, height) = page.size();
    let unit = page.user_unit();
    ((width / unit, height / unit), unit)
}

/// **A page is within the limit, and as large as its picture**: a side past
/// 14 400 is one of larger units, and one that is not keeps the units it has
/// always had, with nothing in the file to say so.
#[test]
fn an_oversized_picture_is_a_page_within_the_limit() {
    for (width, height, unit) in [
        (14_400u32, 2u32, 1.0),
        (14_401, 2, 2.0),
        (3, 28_800, 2.0),
        (28_801, 3, 4.0),
        (2, 40_000, 4.0),
    ] {
        let what = format!("{width} x {height}");
        let bytes = rgb_png(width, height, &picture(width, height));
        for bytes in [
            zip(&[ZipFile::stored("page.png", &bytes)], Damage::None),
            bytes,
        ] {
            let document = open(&bytes);
            let page = document.page(0).expect("a page");
            assert_eq!(page.size(), (f64::from(width), f64::from(height)), "{what}");
            let ((wide, high), points) = units(&document);
            assert_eq!(points, unit, "{what}");
            assert!(wide.max(high) <= MOST, "{what}: {wide} x {high} units");
            let written = document.cos().names_table().lookup(b"UserUnit").is_some();
            assert_eq!(written, unit != 1.0, "{what}");
        }
    }
}

/// **It draws the picture it is**: at one pixel a point every sample is where it
/// was on a page of points, and the work is that of a page of the size, no more.
#[test]
fn an_oversized_picture_draws_pixel_for_pixel() {
    let (width, height) = (14_500, 6);
    let samples = picture(width, height);
    let document = open(&rgb_png(width, height, &samples));
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());
    assert_eq!((bitmap.width, bitmap.height), (width, height));
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    assert_eq!(rows(&bitmap), samples);
}

/// The first three components of every pixel, row by row.
fn rows(bitmap: &Bitmap) -> Vec<u8> {
    let own = bitmap.components();
    let row = |y: usize| &bitmap.data[y * bitmap.stride..][..bitmap.width as usize * own];
    (0..bitmap.height as usize)
        .flat_map(|y| row(y).chunks_exact(own).flat_map(|p| [p[0], p[1], p[2]]))
        .collect()
}

/// What a render of the page at `scale` pixels a point counted.
fn counted(document: &Document, scale: f64) -> Stats {
    let options = RenderOptions {
        scale,
        stats: true,
        ..RenderOptions::default()
    };
    let bitmap = document.page(0).expect("a page").render(&options);
    bitmap.stats.expect("it counted")
}

/// **It is drawn at a bounded cost**, which is counted here and not timed: the
/// pixels of a render are the page's at the scale it is asked for, and never more
/// than [`MAX_PAGE_PIXELS`]; and of a picture that is drawn smaller than it is no
/// more is decoded than the size it is drawn at asks for.
#[test]
fn an_oversized_picture_is_drawn_at_a_bounded_cost() {
    // The most a JPEG can say that it is, in the bytes of one of 16 by 8.
    let mut widest = grey_jpeg(16, 8);
    let frame = widest.windows(2).position(|w| w == [0xFF, 0xC0]);
    let sides = frame.expect("a frame") + 5;
    widest[sides..sides + 4].fill(0xFF);
    let document = open(&widest);
    let page = document.page(0).expect("a page");
    assert_eq!(page.size(), (65_535.0, 65_535.0));
    assert_eq!(units(&document), ((8_191.875, 8_191.875), 8.0));
    for scale in [0.01, 0.5, 1.0, 10.0, 1e9] {
        let options = RenderOptions {
            scale,
            ..RenderOptions::default()
        };
        let (width, height) = page.pixel_size(&options);
        let pixels = u64::from(width) * u64::from(height);
        assert!(pixels <= MAX_PAGE_PIXELS, "{scale}: {width} x {height}");
    }
    let drawn = counted(&document, 0.01);
    assert_eq!(drawn.pixels_rendered, 656 * 656);
    assert_eq!(
        drawn.decoded_image_samples, 0,
        "past what a decode may hold"
    );

    // One that is all there: at an eighth of its size it is decoded at a part of
    // it, and at its own size whole and once.
    let (width, height) = (20_000u32, 64u32);
    let samples = picture(width, height);
    let source = JpegSource {
        width,
        height,
        colour: JpegSourceColour::Rgb,
        stride: width as usize * 3,
        data: &samples,
    };
    let options = JpegOptions {
        sampling: JpegSampling::FourFourFour,
        ..JpegOptions::default()
    };
    let document = open(&jpeg_encode(&source, &options).expect("it encodes"));
    assert_eq!(units(&document), ((10_000.0, 32.0), 2.0));
    let whole = u64::from(width) * u64::from(height);
    let own = counted(&document, 1.0);
    assert_eq!(own.pixels_rendered, whole);
    assert_eq!(own.decoded_image_samples, whole);
    assert_eq!(own.jpeg_samples_transformed, 3 * whole);
    let eighth = counted(&document, 0.125);
    assert_eq!(eighth.pixels_rendered, whole / 64);
    assert!(eighth.decoded_image_samples <= whole / 16);
    assert!(eighth.jpeg_samples_transformed <= 3 * whole / 16);
}
