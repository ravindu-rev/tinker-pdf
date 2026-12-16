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
    Band, BandSink, BandedPage, Document, NetpbmKind, NetpbmSink, PixelFormat, PixelRegion,
    PngSink, RenderOptions, RenderWarning, Screening, DEFAULT_BAND_ROWS,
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

// ---- Past the pixel cap (RC-16.5) ----------------------------------------------

/// The page past the cap: rectangles on a 100-point square, each
/// `(x, y, width, height, grey)` in whole points from the page's top-left
/// corner, its grey a byte whose share of 255 is a fifth, painted in order
/// over the white page. At a whole scale every edge is on a pixel's edge, so
/// every pixel is one rectangle's grey, or white, exactly.
const RECTANGLES: [(u32, u32, u32, u32, u8); 5] = [
    (10, 10, 60, 30, 0),
    (40, 20, 50, 70, 51),
    (5, 50, 30, 45, 102),
    (60, 60, 35, 35, 153),
    (0, 95, 100, 5, 204),
];

/// The page drawing [`RECTANGLES`] in `DeviceGray`, its user space's `y`
/// upward from the bottom.
fn rectangles_page() -> Vec<u8> {
    let mut content = String::new();
    for (x, y, width, height, grey) in RECTANGLES {
        content.push_str(&format!(
            "{} g {x} {} {width} {height} re f\n",
            f64::from(grey) / 255.0,
            100 - y - height
        ));
    }
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}endstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// The grey the rectangles give the point row `y` (from the top) at `scale`
/// pixels a point: a byte a pixel across the page's `100 * scale` pixels.
fn expected_row(y: u32, scale: u32) -> Vec<u8> {
    let mut row = vec![255u8; (100 * scale) as usize];
    for (x0, y0, width, height, grey) in RECTANGLES {
        if (y0..y0 + height).contains(&y) {
            let from = (x0 * scale) as usize;
            let to = ((x0 + width) * scale) as usize;
            row[from..to].fill(grey);
        }
    }
    row
}

/// A writer keeping a file's first 33 bytes — its signature and IHDR — and
/// counting the rest.
#[derive(Default)]
struct Head {
    kept: Vec<u8>,
    written: u64,
}

impl std::io::Write for Head {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let room = 33usize.saturating_sub(self.kept.len()).min(buf.len());
        self.kept.extend_from_slice(&buf[..room]);
        self.written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A sink holding each band of the rectangles page to the greys
/// [`expected_row`] gives, keeping nothing of it, and handing it to a PNG
/// sink that keeps the file's header alone.
struct Rectangles {
    scale: u32,
    png: PngSink<Head>,
    rows: u64,
}

impl BandSink for Rectangles {
    fn begin(&mut self, page: &BandedPage) -> std::io::Result<()> {
        assert_eq!(
            (page.width, page.height, page.format),
            (100 * self.scale, 100 * self.scale, PixelFormat::Gray8),
            "the page at the asked scale"
        );
        self.png.begin(page)
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        let width = (100 * self.scale) as usize;
        let mut point_row = u32::MAX;
        let mut expected = Vec::new();
        for row in 0..band.rows {
            let y = (band.top + row) / self.scale;
            if y != point_row {
                point_row = y;
                expected = expected_row(y, self.scale);
            }
            let at = row as usize * band.stride;
            assert!(
                band.data[at..at + width] == expected[..],
                "row {} is not the rectangles' greys",
                band.top + row
            );
        }
        self.rows += u64::from(band.rows);
        self.png.band(band)
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.png.end()
    }
}

/// **RC-16.5's exit**: a page of pixel-aligned rectangles at a scale whose
/// area passes `MAX_PAGE_PIXELS` — 8 200 pixels a side, 67 240 000 pixels —
/// renders in bands at the asked scale: a PNG header of that size and no
/// `PageScaledDown`, every band's rows the greys the test computes from the
/// rectangles, through a sink that checks each band and keeps none of it.
/// `Page::pixel_size` and a region of the page keep the clamp, and the page
/// under the cap draws in bands exactly as `Page::render` draws it.
#[test]
fn a_page_past_the_pixel_cap_renders_in_bands_at_the_asked_scale() {
    let document = Document::open(rectangles_page()).expect("the page opens");
    let page = document.page(0).expect("a page");
    let scale = 82u32;
    let options = RenderOptions {
        scale: f64::from(scale),
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    let side = 100 * scale;
    assert!(
        u64::from(side) * u64::from(side) > tinker_pdf_render::MAX_PAGE_PIXELS,
        "the scale passes the cap"
    );

    let mut sink = Rectangles {
        scale,
        png: PngSink::new(Head::default()),
        rows: 0,
    };
    let banded = page
        .render_into(&options, DEFAULT_BAND_ROWS, &mut sink)
        .expect("the sink takes every band");
    assert_eq!(sink.rows, u64::from(side), "every row was handed over");
    assert!(
        !banded
            .warnings
            .iter()
            .any(|warning| matches!(warning, RenderWarning::PageScaledDown { .. })),
        "the page was scaled down in bands: {:?}",
        banded.warnings
    );
    let head = sink.png.into_inner();
    assert_eq!(head.kept.get(..8), Some(&b"\x89PNG\r\n\x1a\n"[..]));
    assert_eq!(head.kept.get(12..16), Some(&b"IHDR"[..]));
    assert_eq!(
        head.kept.get(16..24),
        Some(&[side.to_be_bytes(), side.to_be_bytes()].concat()[..]),
        "the IHDR's width and height are the asked scale's"
    );
    assert_eq!(head.kept.get(24..26), Some(&[8u8, 0][..]), "eight-bit grey");
    assert!(head.written > 33, "the rows were written after the header");

    // The doors that draw the page whole keep the clamp.
    let (width, height) = page.pixel_size(&options);
    assert!(
        u64::from(width) * u64::from(height) <= tinker_pdf_render::MAX_PAGE_PIXELS && width < side,
        "pixel_size keeps the clamp: {width} x {height}"
    );
    let corner = page.render(&RenderOptions {
        region: Some(PixelRegion::new(0, 0, 16, 16)),
        ..options.clone()
    });
    assert!(
        corner
            .warnings
            .iter()
            .any(|warning| matches!(warning, RenderWarning::PageScaledDown { .. })),
        "a region keeps the clamp: {:?}",
        corner.warnings
    );

    // Under the cap, the page in bands is the page.
    let under = RenderOptions {
        scale: 10.0,
        ..options
    };
    let whole = page.render(&under);
    assert!(
        !whole
            .warnings
            .iter()
            .any(|warning| matches!(warning, RenderWarning::PageScaledDown { .. })),
        "the page under the cap is drawn at its scale"
    );
    for y in 0..whole.height {
        let at = y as usize * whole.stride;
        assert!(
            whole.data[at..at + whole.width as usize] == expected_row(y / 10, 10)[..],
            "row {y} of the page under the cap"
        );
    }
    let mut sink = Held::new(PngSink::new(Vec::new()));
    let banded = page
        .render_into(&under, 37, &mut sink)
        .expect("the sink takes every band");
    assert!(
        sink.inner.into_inner() == whole.to_png().expect("a picture"),
        "the page under the cap in bands is not the page"
    );
    assert_eq!(banded.warnings, whole.warnings);
}

// ---- a sink's error ------------------------------------------------------------

/// A sink that refuses its page, or the band it is handed `at`, counting the
/// bands it was handed and whether it was told the end.
struct Stopping {
    at: usize,
    refuse_the_page: bool,
    bands: usize,
    ended: bool,
}

impl BandSink for Stopping {
    fn begin(&mut self, _: &BandedPage) -> std::io::Result<()> {
        if self.refuse_the_page {
            return Err(std::io::Error::other("no page"));
        }
        Ok(())
    }

    fn band(&mut self, _: &Band<'_>) -> std::io::Result<()> {
        self.bands += 1;
        if self.bands == self.at {
            return Err(std::io::Error::other("full"));
        }
        Ok(())
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.ended = true;
        Ok(())
    }
}

/// **A sink's error stops the render where it is returned**: the render
/// hands back that error, no band is drawn after it, and the sink is not told
/// the end; a page the sink refuses at `begin` hands over no band. MS-05's
/// one-band cases stop a render so.
#[test]
fn a_sinks_error_stops_the_render_where_it_is_returned() {
    let fixture = every_fixture()
        .into_iter()
        .find(|fixture| fixture.name == "text")
        .expect("the text page");
    with_page(&fixture, |page| {
        let options = RenderOptions::at_dpi(300.0);
        for at in [1usize, 3] {
            let mut sink = Stopping {
                at,
                refuse_the_page: false,
                bands: 0,
                ended: false,
            };
            let error = page
                .render_into(&options, 37, &mut sink)
                .expect_err("the sink stopped the render");
            assert_eq!(error.to_string(), "full");
            assert_eq!(sink.bands, at, "a band after the sink's error");
            assert!(!sink.ended, "the end told after an error");
        }
        let mut sink = Stopping {
            at: 0,
            refuse_the_page: true,
            bands: 0,
            ended: false,
        };
        let error = page
            .render_into(&options, 37, &mut sink)
            .expect_err("the sink refused the page");
        assert_eq!(error.to_string(), "no page");
        assert_eq!((sink.bands, sink.ended), (0, false));
    });
}
