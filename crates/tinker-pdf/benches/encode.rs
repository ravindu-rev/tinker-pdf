//! The encode group: bitmaps and data compressed, and a page's images written
//! as files.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `encode` list names these operations
//! in this order.

mod support;

use std::cell::LazyCell;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use support::{inputs, Group, Per};
use tinker_pdf::{Bitmap, Document, Page, RenderOptions};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{ImageFile, ImageFileKind, ImageFileRefusal};
use tinker_pdf_filters::{
    inflate_raw, jpeg_decode, jpeg_encode, jpx_decode, png_decode, JpegOptions, JpegSource,
    JpegSourceColour, Limits,
};

/// The first page of `bytes` at 150 dpi.
fn at_150(bytes: Vec<u8>) -> Bitmap {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::at_dpi(150.0))
}

/// `bitmap` as PNG, decoded back to its own size.
fn png_round_trip(bitmap: &Bitmap) -> Vec<u8> {
    let png = bitmap.to_png().expect("the bitmap encodes");
    let decoded = png_decode(&png, &Limits::new(1 << 28)).expect("the PNG decodes");
    assert_eq!(
        (decoded.width, decoded.height),
        (bitmap.width, bitmap.height),
        "the PNG is the bitmap's size"
    );
    png
}

/// The pixels of an image of `size`.
fn area((width, height): (u32, u32)) -> Per {
    Per::Pixels(u64::from(width) * u64::from(height))
}

/// `data` deflated by `code`, inflated back to itself.
fn deflate_round_trip(data: &[u8], code: fn(&[u8]) -> Vec<u8>) {
    let coded = code(data);
    let back = inflate_raw(&coded, &Limits::new(data.len() * 2));
    assert!(
        back.complete && back.data == data,
        "inflate gives the input back"
    );
}

/// `data` deflated at the ratio level.
#[cfg(not(tinker_planning_baseline))]
fn deflate_ratio(data: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate_at(data, tinker_pdf_filters::DeflateLevel::Ratio)
}

/// The planning baseline has no levels: its arm runs its own deflate, the
/// encoder the ratio level is held against.
#[cfg(tinker_planning_baseline)]
fn deflate_ratio(data: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate(data)
}

/// `data` deflated at the fast level.
#[cfg(not(tinker_planning_baseline))]
fn deflate_fast(data: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate_at(data, tinker_pdf_filters::DeflateLevel::Fast)
}

/// The planning baseline has no fast level: its arm runs the deflate the
/// gate pairs the operation with (`baseline.json`'s `paired_with`).
#[cfg(tinker_planning_baseline)]
fn deflate_fast(data: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate(data)
}

/// The page's images as files (`Page::image_files`).
#[cfg(not(tinker_planning_baseline))]
fn files_of(page: &Page) -> Vec<Result<ImageFile, ImageFileRefusal>> {
    page.image_files()
}

/// The planning baseline writes no image file: its arm lists the page's
/// images with their samples, which each file's listing decodes.
#[cfg(tinker_planning_baseline)]
fn files_of(page: &Page) -> usize {
    page.images().len()
}

/// Before its runs, the page's four images leave as a JPEG, a TIFF, a JBIG2
/// file and a PNG, the last carrying its soft mask.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_files(page: &Page) {
    let files: Vec<ImageFile> = files_of(page)
        .into_iter()
        .map(|file| file.expect("each image has a file"))
        .collect();
    let kinds: Vec<ImageFileKind> = files.iter().map(|file| file.kind).collect();
    assert_eq!(
        kinds,
        [
            ImageFileKind::Jpeg,
            ImageFileKind::Tiff,
            ImageFileKind::Jbig2,
            ImageFileKind::Png
        ]
    );
    assert!(
        files.iter().all(|file| file.not_carried.is_empty()),
        "every file carries what its image says"
    );
}

/// The planning baseline hands out no file to hold.
#[cfg(tinker_planning_baseline)]
fn holds_the_files(page: &Page) {
    assert_eq!(files_of(page), 4, "the page's images");
}

/// The bytes of one line of `page_like()`'s words: the rows from the first
/// line's top to the second's.
const LINE: std::ops::Range<usize> = 60 * 1240 * 3..84 * 1240 * 3;

/// `data` as a Brotli stream at the level that shares a deflate's place, its
/// search bounded.
#[cfg(not(tinker_planning_baseline))]
fn brotli_ratio(data: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::brotli_compress(data, tinker_pdf_filters::BrotliLevel::Ratio)
}

/// One line of `page` as a Brotli stream at the densest level.
#[cfg(not(tinker_planning_baseline))]
fn brotli_dense(page: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::brotli_compress(&page[LINE], tinker_pdf_filters::BrotliLevel::Dense)
}

/// The planning baseline writes no Brotli: its arm of both operations
/// deflates the whole of the page-like data, the operation the gate pairs
/// each with (`baseline.json`'s `paired_with`).
#[cfg(tinker_planning_baseline)]
fn brotli_ratio(page: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate(page)
}

#[cfg(tinker_planning_baseline)]
fn brotli_dense(page: &[u8]) -> Vec<u8> {
    tinker_pdf_filters::deflate(page)
}

/// Both levels give `page` back, and each in fewer bytes than the ratio
/// level's deflate of the same.
#[cfg(not(tinker_planning_baseline))]
fn brotli_round_trips(page: &[u8]) {
    for (data, coded) in [
        (page, brotli_ratio(page)),
        (&page[LINE], brotli_dense(page)),
    ] {
        let back = tinker_pdf_filters::brotli_decode(&coded, &Limits::new(data.len()));
        assert!(
            back.is_ok_and(|back| back == data),
            "Brotli gives the input back"
        );
        assert!(
            coded.len() < deflate_ratio(data).len(),
            "Brotli is no smaller than deflate"
        );
    }
}

/// The deflate the planning baseline runs is checked where the page-like data
/// is made.
#[cfg(tinker_planning_baseline)]
fn brotli_round_trips(_page: &[u8]) {}

/// The sides of the picture `page_like()` is.
#[cfg(not(tinker_planning_baseline))]
const PAGE_LIKE: (u32, u32) = (1240, 1755);

/// `rgb` as a lossless WebP file: at the fast effort, as a rendered page is
/// written, or at the default one.
#[cfg(not(tinker_planning_baseline))]
fn lossless_webp(rgb: &[u8], (width, height): (u32, u32), fast: bool) -> Vec<u8> {
    use tinker_pdf_filters::{WebpEffort, WebpLosslessOptions, WebpSamples, WebpSource};
    let source = WebpSource {
        width,
        height,
        samples: WebpSamples::Rgb,
        stride: 3 * width as usize,
        data: rgb,
    };
    let effort = if fast {
        WebpEffort::Fast
    } else {
        WebpEffort::default()
    };
    let options = WebpLosslessOptions {
        effort,
        ..WebpLosslessOptions::default()
    };
    tinker_pdf_filters::webp_encode_lossless(&source, &options).expect("a picture a WebP holds")
}

/// The file gives `rgb` back, in fewer bytes than the ratio level's deflate of
/// it.
#[cfg(not(tinker_planning_baseline))]
fn lossless_webp_round_trip(rgb: &[u8], size: (u32, u32), fast: bool) {
    let file = lossless_webp(rgb, size, fast);
    let image = tinker_pdf_filters::webp_decode(&file, &Limits::new(1 << 28));
    let image = image.expect("it decodes");
    assert!(image.complete && image.warnings.is_empty());
    assert_eq!((image.width, image.height), size);
    assert!(
        image.pixels.data() == rgb,
        "the WebP gives the samples back"
    );
    assert!(
        file.len() < deflate_ratio(rgb).len(),
        "WebP is no smaller than deflate"
    );
}

/// What the two JPEG 2000 operations read, at `size`: the samples of
/// `photo(310, 438, 0)`, the picture the decode group's lossless codestream
/// holds.
#[cfg(not(tinker_planning_baseline))]
fn jpeg_2000_input((width, height): (u32, u32)) -> Vec<u8> {
    inputs::store().bytes("photo-310x438.rgb", || inputs::photo(width, height, 0))
}

/// The planning baseline reads that codestream itself.
#[cfg(tinker_planning_baseline)]
fn jpeg_2000_input(_size: (u32, u32)) -> Vec<u8> {
    let name = "reversible-310x438.jp2";
    inputs::store().bytes(name, || inputs::committed_data(name))
}

/// `photo`'s RGB as a JPEG 2000 codestream behind a component transform, at
/// the encoder's defaults otherwise: by the 5/3 without loss, or by the 9/7 in
/// 256 steps over the range of each sub-band of the highest resolution, one a
/// sample value, and in twice as many at each resolution below it.
#[cfg(not(tinker_planning_baseline))]
fn jpeg_2000(photo: &[u8], (width, height): (u32, u32), reversible: bool) -> Vec<u8> {
    use tinker_pdf_filters::{
        jpx_encode, JpxCoding, JpxColour, JpxOptions, JpxSource, JpxStep, JpxSteps,
    };
    let source = JpxSource {
        width,
        height,
        components: 3,
        precision: 8,
        signed: false,
        colour: JpxColour::Srgb,
        stride: 3 * width as usize,
        data: photo,
    };
    let options = JpxOptions {
        component_transform: true,
        ..JpxOptions::default()
    };
    // An exponent is how many times a sub-band's range is halved, and (E-5)
    // takes one from the lowest sub-band's at each resolution above the first.
    let lowest = JpxStep {
        exponent: source.precision + options.levels - 1,
        mantissa: 0,
    };
    let coding = if reversible {
        JpxCoding::Reversible
    } else {
        JpxCoding::Irreversible(JpxSteps::Derived(lowest))
    };
    jpx_encode(&source, &JpxOptions { coding, ..options }).expect("the photo encodes")
}

/// The planning baseline writes no JPEG 2000: its arm of both operations
/// decodes the codestream it is handed, which is the same picture's
/// coefficients through the same coding passes the other way.
#[cfg(tinker_planning_baseline)]
fn jpeg_2000(codestream: &[u8], _size: (u32, u32), _reversible: bool) -> Vec<u8> {
    jpx_decode(codestream, &Limits::new(1 << 28), &mut Vec::new())
        .expect("the codestream decodes")
        .samples
}

/// `photo` written and decoded back: to itself where `reversible`, and
/// otherwise at a peak signal-to-noise ratio of 40 dB or more, though not to
/// itself.
#[cfg(not(tinker_planning_baseline))]
fn jpeg_2000_round_trip(photo: &[u8], size: (u32, u32), reversible: bool) {
    let written = jpeg_2000(photo, size, reversible);
    let mut warnings = Vec::new();
    let image = jpx_decode(&written, &Limits::new(1 << 28), &mut warnings).expect("it decodes");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((image.width, image.height), size);
    holds_to(&image.samples, photo, reversible);
}

/// `samples` are `photo`'s: every one of them where nothing was to be lost, and
/// otherwise at 40 dB or more, though not every one.
#[cfg(not(tinker_planning_baseline))]
fn holds_to(samples: &[u8], photo: &[u8], exactly: bool) {
    assert_eq!(samples.len(), photo.len());
    let squares = samples.iter().zip(photo);
    let error: u64 = squares.map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum();
    if exactly {
        assert_eq!(error, 0, "the file is the photo");
    } else {
        // 40 dB is a mean squared error of a ten-thousandth of 255 squared.
        let most = 255 * 255 * photo.len() as u64 / 10_000;
        assert!(
            (1..=most).contains(&error),
            "a squared error of {error}, of {most} at 40 dB"
        );
    }
}

/// The codestream the planning baseline decodes is one the decode group checks.
#[cfg(tinker_planning_baseline)]
fn jpeg_2000_round_trip(_codestream: &[u8], _size: (u32, u32), _reversible: bool) {}

/// `photo`'s RGB as a JPEG, as `options` say.
fn jpeg_of(photo: &[u8], (width, height): (u32, u32), options: &JpegOptions) -> Vec<u8> {
    let source = JpegSource {
        width,
        height,
        colour: JpegSourceColour::Rgb,
        stride: 3 * width as usize,
        data: photo,
    };
    jpeg_encode(&source, options).expect("the photo encodes")
}

/// `photo` by the progressive process, on Huffman tables of each scan's own.
#[cfg(not(tinker_planning_baseline))]
fn progressive_jpeg(photo: &[u8], size: (u32, u32)) -> Vec<u8> {
    let options = JpegOptions {
        process: tinker_pdf_filters::JpegProcess::Progressive,
        huffman: tinker_pdf_filters::JpegHuffman::Optimised,
        ..JpegOptions::default()
    };
    jpeg_of(photo, size, &options)
}

/// The planning baseline writes no progressive JPEG: its arm writes the
/// baseline one, of the same coefficients.
#[cfg(tinker_planning_baseline)]
fn progressive_jpeg(photo: &[u8], size: (u32, u32)) -> Vec<u8> {
    jpeg_of(photo, size, &JpegOptions::default())
}

/// `photo` as a progressive JPEG, decoded to the samples of the baseline one
/// and no larger than it.
fn progressive_jpeg_round_trip(photo: &[u8], size: (u32, u32)) {
    let baseline = jpeg_of(photo, size, &JpegOptions::default());
    let progressive = progressive_jpeg(photo, size);
    let samples = |jpeg: &[u8]| {
        let image = jpeg_decode(jpeg, 1 << 28).expect("the JPEG decodes");
        assert_eq!((image.width, image.height), size);
        image.data
    };
    assert!(
        samples(&progressive) == samples(&baseline),
        "the progressive JPEG decodes to the baseline's samples exactly"
    );
    assert!(progressive.len() <= baseline.len(), "in no more bytes");
}

/// `photo`'s RGB as a JPEG XR file: without loss at the encoder's defaults, or
/// with its blocks lapped over and every coefficient in steps of four sample
/// values.
#[cfg(not(tinker_planning_baseline))]
fn jpeg_xr(photo: &[u8], (width, height): (u32, u32), lossless: bool) -> Vec<u8> {
    use tinker_pdf_filters::{
        JxrChannels, JxrCoding, JxrOptions, JxrOverlap, JxrQuantizers, JxrSource,
    };
    let source = JxrSource {
        width,
        height,
        channels: JxrChannels::Rgb,
        bits_per_component: 8,
        stride: 3 * width as usize,
        data: photo,
    };
    let options = if lossless {
        JxrOptions::default()
    } else {
        JxrOptions {
            coding: JxrCoding::Lossy(JxrQuantizers::uniform(16)),
            overlap: JxrOverlap::Samples,
            ..JxrOptions::default()
        }
    };
    tinker_pdf_filters::jxr_encode(&source, &options).expect("the photo encodes")
}

/// The planning baseline writes no JPEG XR: its arm of both operations writes
/// the baseline JPEG of the same photo, a transform of its blocks and a
/// variable-length code of them too.
#[cfg(tinker_planning_baseline)]
fn jpeg_xr(photo: &[u8], size: (u32, u32), _lossless: bool) -> Vec<u8> {
    jpeg_of(photo, size, &JpegOptions::default())
}

/// `photo` written and decoded back: to itself where `lossless`, and otherwise
/// at a peak signal-to-noise ratio of 40 dB or more, though not to itself.
#[cfg(not(tinker_planning_baseline))]
fn jpeg_xr_round_trip(photo: &[u8], size: (u32, u32), lossless: bool) {
    let written = jpeg_xr(photo, size, lossless);
    let image = tinker_pdf_filters::jxr_decode(&written, &Limits::new(1 << 28));
    let image = image.expect("it decodes");
    assert!(image.complete && image.warnings.is_empty());
    assert_eq!((image.width, image.height), size);
    holds_to(&image.data, photo, lossless);
}

/// The JPEG the planning baseline writes is one the progressive JPEG's
/// operation checks.
#[cfg(tinker_planning_baseline)]
fn jpeg_xr_round_trip(_photo: &[u8], _size: (u32, u32), _lossless: bool) {}

/// A scan as JBIG2, its rows 1 for black as T.88 codes them: the shapes it
/// repeats, for a reader's globals, and the page that places them.
#[cfg(not(tinker_planning_baseline))]
fn jbig2_symbols(black: &[u8], (width, height): (u32, u32)) -> (Vec<u8>, Vec<u8>) {
    let scan = tinker_pdf_filters::Jbig2Raster {
        width,
        height,
        stride: width.div_ceil(8) as usize,
        data: black,
    };
    let coding = tinker_pdf_filters::Jbig2PageCoding::Symbols { overhead: 0 };
    let page = tinker_pdf_filters::jbig2_page(&scan, coding).expect("the scan encodes");
    (page.globals, page.stream)
}

/// The planning baseline writes no symbols: its arm codes the scan as one
/// generic region, which is where the search for them starts.
#[cfg(tinker_planning_baseline)]
fn jbig2_symbols(black: &[u8], (width, height): (u32, u32)) -> (Vec<u8>, Vec<u8>) {
    let scan = tinker_pdf_filters::Jbig2GenericSource {
        width,
        height,
        template: 0,
        tpgdon: true,
        at: [(3, -1), (-3, -1), (2, -2), (-2, -2)],
        stride: width.div_ceil(8) as usize,
        data: black,
    };
    let region = tinker_pdf_filters::jbig2_generic_region_segment(&scan, 0, 0, 0);
    (Vec::new(), region.expect("the scan encodes"))
}

/// The scan is coded as symbols, and decodes to itself under the least work a
/// reader of it allows.
#[cfg(not(tinker_planning_baseline))]
fn jbig2_symbols_round_trip(black: &[u8], (width, height): (u32, u32)) {
    let (globals, stream) = jbig2_symbols(black, (width, height));
    assert!(!globals.is_empty(), "the scan repeats its letters");
    let params = tinker_pdf_filters::Jbig2Params {
        globals: &globals,
        width,
        height,
        work_ceiling: Some(u64::from(width) * u64::from(height)),
    };
    let mut warnings = Vec::new();
    let page = tinker_pdf_filters::jbig2_decode(&stream, &params, black.len(), &mut warnings);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(
        page.is_ok_and(|page| page == black),
        "JBIG2 gives the scan back"
    );
}

/// The region the planning baseline writes is one the decode group checks.
#[cfg(tinker_planning_baseline)]
fn jbig2_symbols_round_trip(_black: &[u8], _size: (u32, u32)) {}

fn encode(c: &mut Criterion) {
    // A render's bitmap, which crosses a paired run as its pixels.
    let text = LazyCell::new(|| {
        let text = inputs::store().bitmap("dense-1-at-150.pixels", || at_150(inputs::dense(1, 0)));
        png_round_trip(&text);
        text
    });
    let blank = LazyCell::new(|| {
        let blank =
            inputs::store().bitmap("near-blank-at-150.pixels", || at_150(inputs::near_blank()));
        png_round_trip(&blank);
        blank
    });
    let page_like = LazyCell::new(|| {
        let page_like = inputs::store().bytes("page-like.rgb", inputs::page_like);
        assert_eq!(page_like.len(), inputs::PAGE_BYTES);
        let inked = page_like.chunks(3).filter(|pixel| pixel[0] < 128).count();
        assert!(
            (1240 * 1755 / 20..1240 * 1755 / 6).contains(&inked),
            "about a tenth of the page-like pixels are inked: {inked}"
        );
        deflate_round_trip(&page_like, deflate_ratio);
        page_like
    });
    let photo_like = LazyCell::new(|| {
        let photo_like = inputs::store().bytes("photo-like.rgb", inputs::photo_like);
        assert_eq!(photo_like.len(), inputs::PAGE_BYTES);
        deflate_round_trip(&photo_like, deflate_ratio);
        photo_like
    });

    let picture_size = inputs::scan_part(8);
    let picture = LazyCell::new(|| jpeg_2000_input(picture_size));
    let photo_size = inputs::scan_part(2);
    let photo = LazyCell::new(|| {
        inputs::store().bytes("photo-1240x1754.rgb", || {
            inputs::photo(photo_size.0, photo_size.1, 0)
        })
    });
    let scan = LazyCell::new(|| {
        let (width, height, white) =
            inputs::store().scan("scan-150.bits", || inputs::scan_at(150.0));
        let black: Vec<u8> = white.iter().map(|byte| !byte).collect();
        (black, (width, height))
    });

    let mut group = Group::new(c, "encode");

    group.operation("PNG of the 1240x1755 text page", |op| {
        op.per(support::pixels(&text));
        op.iter(|| black_box(text.to_png()));
    });
    group.operation("PNG of the near-blank page", |op| {
        op.per(Per::Pixels(
            2 * u64::from(blank.width) * u64::from(blank.height),
        ));
        op.iter(|| {
            for _ in 0..2 {
                black_box(blank.to_png());
            }
        });
    });
    group.operation("deflate page-like data", |op| {
        op.per(Per::Bytes(page_like.len() as u64));
        op.iter(|| black_box(deflate_ratio(&page_like)));
    });
    group.operation("deflate photo-like data", |op| {
        op.per(Per::Bytes(photo_like.len() as u64));
        op.iter(|| black_box(deflate_ratio(&photo_like)));
    });
    group.operation("deflate page-like data, fast level", |op| {
        deflate_round_trip(&page_like, deflate_fast);
        op.per(Per::Bytes(page_like.len() as u64));
        op.iter(|| black_box(deflate_fast(&page_like)));
    });
    group.operation("deflate photo-like data, fast level", |op| {
        deflate_round_trip(&photo_like, deflate_fast);
        op.per(Per::Bytes(photo_like.len() as u64));
        op.iter(|| black_box(deflate_fast(&photo_like)));
    });
    group.operation("Brotli page-like data", |op| {
        brotli_round_trips(&page_like);
        op.per(Per::Bytes(page_like.len() as u64));
        op.iter(|| black_box(brotli_ratio(&page_like)));
    });
    group.operation("Brotli a line of page-like data, dense level", |op| {
        brotli_round_trips(&page_like);
        op.per(Per::Bytes(LINE.len() as u64));
        op.iter(|| black_box(brotli_dense(&page_like)));
    });
    // The planning baseline writes no WebP: its arm of both operations is the
    // deflate the gate pairs each with (`baseline.json`'s `paired_with`).
    group.operation("lossless WebP page-like data, fast effort", |op| {
        op.per(Per::Bytes(page_like.len() as u64));
        #[cfg(not(tinker_planning_baseline))]
        {
            lossless_webp_round_trip(&page_like, PAGE_LIKE, true);
            op.iter(|| black_box(lossless_webp(&page_like, PAGE_LIKE, true)));
        }
        #[cfg(tinker_planning_baseline)]
        op.iter(|| black_box(tinker_pdf_filters::deflate(&page_like)));
    });
    group.operation("lossless WebP of the 310x438 photo", |op| {
        op.per(area(picture_size));
        #[cfg(not(tinker_planning_baseline))]
        {
            lossless_webp_round_trip(&picture, picture_size, false);
            op.iter(|| black_box(lossless_webp(&picture, picture_size, false)));
        }
        #[cfg(tinker_planning_baseline)]
        op.iter(|| black_box(tinker_pdf_filters::deflate(&photo_like)));
    });
    group.operation("reversible JPEG 2000 of the 310x438 photo", |op| {
        jpeg_2000_round_trip(&picture, picture_size, true);
        op.per(area(picture_size));
        op.iter(|| black_box(jpeg_2000(&picture, picture_size, true)));
    });
    group.operation("irreversible JPEG 2000 of the 310x438 photo", |op| {
        jpeg_2000_round_trip(&picture, picture_size, false);
        op.per(area(picture_size));
        op.iter(|| black_box(jpeg_2000(&picture, picture_size, false)));
    });
    group.operation("progressive JPEG of the 1240x1754 photo", |op| {
        progressive_jpeg_round_trip(&photo, photo_size);
        op.per(area(photo_size));
        op.iter(|| black_box(progressive_jpeg(&photo, photo_size)));
    });
    group.operation("lossless JPEG XR of the 1240x1754 photo", |op| {
        jpeg_xr_round_trip(&photo, photo_size, true);
        op.per(area(photo_size));
        op.iter(|| black_box(jpeg_xr(&photo, photo_size, true)));
    });
    group.operation("lossy JPEG XR of the 1240x1754 photo", |op| {
        jpeg_xr_round_trip(&photo, photo_size, false);
        op.per(area(photo_size));
        op.iter(|| black_box(jpeg_xr(&photo, photo_size, false)));
    });
    group.operation("JBIG2 symbols of the 1240x1755 scan", |op| {
        let (black, size) = &*scan;
        jbig2_symbols_round_trip(black, *size);
        op.per(area(*size));
        op.iter(|| black_box(jbig2_symbols(black, *size)));
    });

    // FT-29.10: a page's images handed back as files, each decoded for the
    // list and then passed through as its codec's own file or, coded by none,
    // written as a PNG.
    group.operation("write a page's images as files", |op| {
        let page = Document::open(
            inputs::store().bytes("kinds-of-image.pdf", inputs::kinds_of_image_page),
        )
        .expect("it opens")
        .page(0)
        .expect("a page");
        holds_the_files(&page);
        op.per(Per::Pages(1));
        op.iter(move || black_box(files_of(&page)));
    });

    group.finish();
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = encode
}
criterion_main!(benches);
