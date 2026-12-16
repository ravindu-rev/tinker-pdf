//! **A page rendered in bands is the page** (RC-16,
//! `docs/design/banded-output.md`): a render drawn a band at a time into a
//! sink, each band a region of the page in its one frame (ruling 5) handed
//! over as soon as it is drawn, writes the file the page drawn whole writes,
//! byte for byte.
//!
//! The pages are `region_support`'s, which `render_regions.rs` tiles and
//! `guards.rs`'s A9 draws in bands: text, a shading, an image and strokes,
//! turned and cropped; group, mask, tiling-cell and mesh canvases; the pen,
//! one-bit images and JPEGs decoded at the size they are drawn; the stroked
//! frame, the page of annotations, and ruling 5's named exception and its
//! class, whose runs of images the cuts must not part. Every sink here is
//! held to the sink's contract as it is handed the bands
//! ([`Held`]): begun once, each row in exactly one band, the bands in order,
//! ended once.

mod written_support;

use tinker_pdf::{
    Band, BandSink, BandedPage, Document, NetpbmKind, NetpbmSink, PixelFormat, PngSink,
    RenderOptions, Screening, DEFAULT_BAND_ROWS,
};

mod region_support;
mod render_support;
use region_support::{every_fixture, Fixture};
use render_support::ink;

// ---- the sink's contract ------------------------------------------------------

/// A sink holding a render to the contract and handing everything on to
/// `inner`: `begin` once with the page, each band once, in order and top to
/// bottom, every row of the page in exactly one, each band's rows in its
/// bytes, and `end` once after the last.
struct Held<S> {
    inner: S,
    page: Option<BandedPage>,
    /// The page row the next band must start at.
    next: u32,
    bands: usize,
    ended: bool,
}

impl<S: BandSink> Held<S> {
    fn new(inner: S) -> Held<S> {
        Held {
            inner,
            page: None,
            next: 0,
            bands: 0,
            ended: false,
        }
    }
}

impl<S: BandSink> BandSink for Held<S> {
    fn begin(&mut self, page: &BandedPage) -> std::io::Result<()> {
        assert!(self.page.is_none(), "the page began twice");
        self.next = page.top;
        self.page = Some(page.clone());
        self.inner.begin(page)
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        let page = self.page.as_ref().expect("a band before the page began");
        assert!(!self.ended, "a band after the end");
        assert_eq!(
            band.top, self.next,
            "band {} starts at row {}, the row after the last band is {}",
            self.bands, band.top, self.next
        );
        assert!(band.rows >= 1, "an empty band");
        assert!(
            band.top + band.rows <= page.top + page.height,
            "a band past the page's last row"
        );
        let row = page.width as usize * page.format.pixel_bytes();
        assert!(
            band.stride >= row && band.data.len() >= band.stride * (band.rows as usize - 1) + row,
            "a band short of its rows"
        );
        self.next += band.rows;
        self.bands += 1;
        self.inner.band(band)
    }

    fn end(&mut self) -> std::io::Result<()> {
        let page = self.page.as_ref().expect("an end before the page began");
        assert!(!self.ended, "the page ended twice");
        assert_eq!(
            self.next,
            page.top + page.height,
            "the page ended with rows not handed over"
        );
        self.ended = true;
        self.inner.end()
    }
}

// ---- the matrix ----------------------------------------------------------------

/// 300 dpi, and `render_regions.rs`'s seven scales.
const SCALES: [f64; 8] = [300.0 / 72.0, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];

/// Every format a page comes back in: the six light formats and ink, at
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

/// A page in `format` at `scale`: opaque, transparent, and transparent and
/// premultiplied; ink asked for by name with `allow_cmyk`.
fn variants(format: PixelFormat, scale: f64) -> [RenderOptions; 3] {
    let base = RenderOptions {
        scale,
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

/// A fixture's page, held to its ink floor first: a blank page bands
/// perfectly and proves nothing.
#[track_caller]
fn with_page(fixture: &Fixture, body: impl FnOnce(&tinker_pdf::Page)) {
    let document = Document::open(fixture.bytes.clone()).expect("the fixture opens");
    let page = document.page(0).expect("a page");
    let drawn = ink(&page.render(&RenderOptions::default()));
    assert!(
        drawn >= fixture.least_ink,
        "the {} fixture painted {drawn} pixels, fewer than the {} it must",
        fixture.name,
        fixture.least_ink
    );
    body(&page);
}

/// Runs `each` over the fixtures on as many threads as the machine has,
/// each fixture whole on one; a panic on any is the test's.
fn on_every_fixture(each: impl Fn(&Fixture) -> usize + Sync) -> usize {
    let fixtures = every_fixture();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(fixture) = fixtures.get(at) else {
                    break;
                };
                let done = each(fixture);
                total.fetch_add(done, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    total.into_inner()
}

/// The first byte at which two files part, for a failure's message.
fn parted(a: &[u8], b: &[u8]) -> String {
    match a.iter().zip(b).position(|(x, y)| x != y) {
        Some(at) => format!("they part at byte {at}"),
        None => format!("one is {} bytes and the other {}", a.len(), b.len()),
    }
}

// ---- the exit ------------------------------------------------------------------

/// **RC-16.3's exit**: every region fixture, at 300 dpi and at
/// `render_regions.rs`'s seven scales, in each page format, opaque,
/// transparent and premultiplied, rendered in bands of 1, 37 and 256 rows
/// and of the page's height into a PNG sink, is `page.render(&options)
/// .to_png()` byte for byte, the sink handed each band once and in order,
/// and the render's warnings are the page's.
#[test]
fn a_page_rendered_in_bands_to_png_is_the_whole_page_png() {
    let compared = on_every_fixture(|fixture| {
        let mut compared = 0;
        with_page(fixture, |page| {
            let list = page.display_list();
            for scale in SCALES {
                for format in PAGE_FORMATS {
                    for options in variants(format, scale) {
                        let whole = page.render(&options);
                        let png = whole.to_png().expect("a rendered page is a picture");
                        let what = format!(
                            "{} at {scale}x in {format:?}{}{}",
                            fixture.name,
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
                        for rows in [1, 37, 256, whole.height] {
                            let mut sink = Held::new(PngSink::new(Vec::new()));
                            let banded = list
                                .render_into(&options, rows, &mut sink)
                                .unwrap_or_else(|e| panic!("{what} in {rows}-row bands: {e}"));
                            assert!(sink.ended, "{what} in {rows}-row bands: never ended");
                            let file = sink.inner.into_inner();
                            assert!(
                                file == png,
                                "{what} in {rows}-row bands is not the page's PNG: {}",
                                parted(&file, &png)
                            );
                            assert_eq!(
                                banded.warnings, whole.warnings,
                                "{what} in {rows}-row bands: not the page's warnings"
                            );
                            compared += 1;
                        }
                    }
                }
            }
        });
        compared
    });
    println!("banded-output: RAN {compared} banded PNGs, each the whole page's byte for byte");
}

/// `Page::render_into` records the page for the call and draws as its
/// display list does: the same file, at the default band height and at a
/// height that does not divide the page, and a zero height reads as
/// [`DEFAULT_BAND_ROWS`].
#[test]
fn a_page_drawn_in_bands_through_the_page_is_its_lists() {
    let compared = on_every_fixture(|fixture| {
        let mut compared = 0;
        with_page(fixture, |page| {
            let list = page.display_list();
            let options = RenderOptions::at_dpi(300.0);
            let whole = page.render(&options).to_png().expect("a picture");
            for rows in [0, DEFAULT_BAND_ROWS, 37] {
                let mut through_page = Held::new(PngSink::new(Vec::new()));
                page.render_into(&options, rows, &mut through_page)
                    .expect("the sink takes every band");
                let mut through_list = Held::new(PngSink::new(Vec::new()));
                list.render_into(&options, rows, &mut through_list)
                    .expect("the sink takes every band");
                assert_eq!(
                    through_page.bands, through_list.bands,
                    "{}: {rows}-row bands",
                    fixture.name
                );
                let file = through_page.inner.into_inner();
                assert!(file == whole, "{}: {rows}-row bands", fixture.name);
                assert!(file == through_list.inner.into_inner(), "{}", fixture.name);
                compared += 1;
            }
        });
        compared
    });
    println!("banded-output: RAN {compared} pages drawn in bands through Page::render_into");
}

// ---- Netpbm in bands (RC-16.4) -------------------------------------------------

/// Every member FO-01 writes, PBM and the inkmap by each screening.
fn netpbm_kinds() -> Vec<NetpbmKind> {
    let mut out = vec![NetpbmKind::Pgm, NetpbmKind::Ppm, NetpbmKind::Pam];
    for screening in [
        Screening::OrderedDither,
        Screening::ErrorDiffusion,
        Screening::Halftones,
    ] {
        out.push(NetpbmKind::Pbm(screening));
        out.push(NetpbmKind::Pkm(screening));
    }
    out
}

/// A sink handing every call on to a Netpbm sink of each kind: one render in
/// bands writing every member at once.
struct EveryMember(Vec<NetpbmSink<Vec<u8>>>);

impl BandSink for EveryMember {
    fn begin(&mut self, page: &BandedPage) -> std::io::Result<()> {
        self.0.iter_mut().try_for_each(|sink| sink.begin(page))
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        self.0.iter_mut().try_for_each(|sink| sink.band(band))
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.0.iter_mut().try_for_each(BandSink::end)
    }
}

/// The renders the files are written from, at 300 dpi: grey, grey with
/// alpha on a transparent page, RGB, RGB with alpha on a transparent and
/// premultiplied page, ink, and sixteen bits — so each member meets a band
/// it holds as it stands and bands it converts, PAM under each of its tuple
/// types.
fn netpbm_renders() -> Vec<RenderOptions> {
    let at = |format: PixelFormat, transparent: bool, premultiplied: bool| RenderOptions {
        format,
        transparent,
        premultiplied,
        allow_cmyk: format.narrow() == PixelFormat::CmykA8,
        ..RenderOptions::at_dpi(300.0)
    };
    vec![
        at(PixelFormat::Gray8, false, false),
        at(PixelFormat::GrayA8, true, false),
        at(PixelFormat::Rgb8, false, false),
        at(PixelFormat::Rgba8, true, true),
        at(PixelFormat::CmykA8, false, false),
        at(PixelFormat::Rgba16, true, true),
    ]
}

/// **RC-16.4's exit**: every Netpbm member FO-01 writes — PGM, PPM, PAM, and
/// PBM and the inkmap by each screening — of each region fixture at 300 dpi,
/// rendered in bands of 1, 37 and 256 rows into a `NetpbmSink`, is the file
/// `Bitmap::to_netpbm` writes for the page drawn whole, byte for byte: the
/// halftone's state carried from band to band is the whole page's.
#[test]
fn a_page_rendered_in_bands_to_netpbm_is_the_whole_page_file() {
    let kinds = netpbm_kinds();
    let compared = on_every_fixture(|fixture| {
        let mut compared = 0;
        with_page(fixture, |page| {
            let list = page.display_list();
            for options in netpbm_renders() {
                let whole = page.render(&options);
                let files: Vec<Vec<u8>> = kinds
                    .iter()
                    .map(|&kind| whole.to_netpbm(kind).expect("a rendered page is a picture"))
                    .collect();
                for rows in [1, 37, 256] {
                    let mut sink = Held::new(EveryMember(
                        kinds
                            .iter()
                            .map(|&kind| NetpbmSink::new(kind, Vec::new()))
                            .collect(),
                    ));
                    list.render_into(&options, rows, &mut sink)
                        .unwrap_or_else(|e| panic!("{} in {rows}-row bands: {e}", fixture.name));
                    for ((kind, file), banded) in kinds.iter().zip(&files).zip(sink.inner.0) {
                        let banded = banded.into_inner();
                        assert!(
                            banded == *file,
                            "{} in {:?} as {kind:?} in {rows}-row bands is not the page's \
                             file: {}",
                            fixture.name,
                            options.format,
                            parted(&banded, file)
                        );
                        compared += 1;
                    }
                }
            }
        });
        compared
    });
    println!("banded-output: RAN {compared} banded Netpbm files, each the whole page's");
}
