//! The render group: pages drawn into bitmaps.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `render` list names these operations
//! in this order.
//!
//! Each operation is sized into the set's 20-300 ms window on the hosted
//! runner (`docs/design/performance.md`). One a full page draws too long on
//! draws a part of it: a *half-size* page is half of A4 each way and a
//! *quarter-size* one a quarter, its text, its image or its shading a
//! quarter or a sixteenth of the page's (`inputs::page_part`); fewer paths
//! or pages where the input is a count; and the shorter operations repeated
//! inside an iteration, their unit counting every call. The bitmap toolbox's
//! two scales count the pixels of the render they scale, which the planning
//! baseline's arm draws in their place, and the forced-colour render the
//! default render's, which it draws in that one's; no run has timed the
//! three yet, so the design's render table gives their window as untimed.
//! The coverage rows — the 250 paths under the centre and any-part rules and
//! at a 4-bit graphics level, and the text page at a 4-bit text level — stand
//! beside the default renders of the same pages, which the planning
//! baseline's arm draws in their place, and are untimed too, as is the text
//! page with stem darkening on, beside the same render, and the text page's
//! text in Liberation Sans with hinting off and on (FT-04b.15). So are the
//! two separations rows, a page's plates, whose pages the planning baseline's arm
//! draws as their process inks in their place, and the two command stream
//! rows, the text page's stream written and the page drawn from it, in whose
//! place that arm draws the text page at 150 dpi; and so is the page of
//! colour glyphs, the write group's page (`support::colour`), which the
//! planning baseline's arm sets in the face's outlines.
//!
//! The two substituted text page operations draw the text page's text in
//! unembedded Helvetica through a host's face, Liberation Sans, with the
//! document's metric matching off and on (FT-14.5a,
//! `docs/design/metric-substitution.md`); the planning baseline, which has no
//! metric matching, draws the page off in the on one's place, and no run has
//! timed either, so the design's render table gives their window as untimed.
//!
//! The substituted bold italic page is the same text in an unembedded bold
//! italic the host draws in the same upright regular face, metric matching on
//! (FT-14.7): each glyph emboldened, scaled, fitted and sheared. The planning
//! baseline draws the page as that revision does, in the face's own glyphs,
//! and no run has timed it either.
//!
//! The two CJK operations draw a page of unembedded CJK text through the
//! bundled face (FT-01.11), which a process makes ready on its first request
//! for it: its first render through the CLI, a process a call, and a second
//! in-process after an untimed first. They need the face, so they are
//! declared with `cjk-fonts`, which the set is built with as it is with
//! `hyphenation` (`docs/verification.md`, "The benches") and which
//! `bundled-fonts` turns on; a build without it leaves them out, and the
//! planning baseline, which has no such feature, has no side on them. No run
//! has timed them yet, so the design's render table gives their window as
//! untimed.

mod support;

use std::cell::LazyCell;
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use support::cli::Cli;
use support::{colour, every_page_on, inputs, Group, Per};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{
    write::{self, AppendOptions},
    CacheLimits, DisplayList, OpenOptions, Parallelism,
};
use tinker_pdf::{
    Bitmap, Document, FontProvider, Page, RenderOptions, RenderWarning, SampleCodec,
    SimpleFontProvider,
};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{CommandStream, ForcedColours, HardEdge, SeparationOptions, Separations};
#[cfg(tinker_planning_baseline)]
use tinker_pdf::{PixelFormat, PixelRegion, WriteMode, WriteOptions};
use tinker_pdf_cos::ObjRef;

/// `bitmap`, the text page's 150-dpi render, resized to `width` by `height`
/// by the bitmap toolbox's scale.
#[cfg(not(tinker_planning_baseline))]
fn scaled(_page: &Page, bitmap: &Bitmap, width: u32, height: u32) -> Bitmap {
    bitmap.scaled(width, height).expect("a render is a picture")
}

/// The planning baseline has no scale: its arm renders the text page at
/// 150 dpi, which made the bitmap, in the scale's place — the operation the
/// gate pairs this one with (`baseline.json`'s `paired_with`).
#[cfg(tinker_planning_baseline)]
fn scaled(page: &Page, _bitmap: &Bitmap, _width: u32, _height: u32) -> Bitmap {
    page.render(&RenderOptions::at_dpi(150.0))
}

/// 150 dpi in forced colours, black on white, with fill-to-stroke.
#[cfg(not(tinker_planning_baseline))]
fn forced_at_150() -> RenderOptions {
    RenderOptions {
        forced_colours: Some(ForcedColours {
            fill_to_stroke: true,
            ..ForcedColours::default()
        }),
        ..RenderOptions::at_dpi(150.0)
    }
}

/// The planning baseline has no forced colours: its arm draws the default
/// render in their place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn forced_at_150() -> RenderOptions {
    RenderOptions::at_dpi(150.0)
}

/// 150 dpi with text drawn in a panel's RGB stripes (RC-10.7a,
/// `docs/design/lcd-text.md`).
#[cfg(not(tinker_planning_baseline))]
fn stripes_at_150() -> RenderOptions {
    RenderOptions {
        subpixel: Some(tinker_pdf::SubpixelOrder::Rgb),
        ..RenderOptions::at_dpi(150.0)
    }
}

/// The planning baseline draws no text in stripes: its arm draws the default
/// render in their place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn stripes_at_150() -> RenderOptions {
    RenderOptions::at_dpi(150.0)
}

/// 150 dpi with every filled glyph's stems darkened (FT-04a.5,
/// `docs/design/hinting.md`, "Stem darkening").
#[cfg(not(tinker_planning_baseline))]
fn darkened_at_150() -> RenderOptions {
    RenderOptions {
        stem_darkening: true,
        ..RenderOptions::at_dpi(150.0)
    }
}

/// The planning baseline darkens no stem: its arm draws the default render
/// in its place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn darkened_at_150() -> RenderOptions {
    RenderOptions::at_dpi(150.0)
}

/// 72 dpi with each glyph drawn from what its face's instructions fit at its
/// size (FT-04b.15, `docs/design/hinting.md`).
#[cfg(not(tinker_planning_baseline))]
fn hinted_at_72() -> RenderOptions {
    RenderOptions {
        hinting: tinker_pdf::Hinting::Font,
        ..RenderOptions::at_dpi(72.0)
    }
}

/// The planning baseline runs no instruction: its arm draws the page
/// unhinted in its place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn hinted_at_72() -> RenderOptions {
    RenderOptions::at_dpi(72.0)
}

/// The text page's text in Liberation Sans ([`inputs::dense_sans`]), opened:
/// held before it is timed to draw through the face it embeds, reporting
/// nothing and inking its glyphs, and with hinting on to draw otherwise than
/// it does unhinted, so the hinted row draws outlines the face's instructions
/// fitted.
fn sans_text_page() -> Page {
    let page = Document::open(stored("dense-sans-1.pdf", || inputs::dense_sans(1, 0)))
        .expect("the sans text page opens")
        .page(0)
        .expect("a page");
    let unhinted = page.render(&RenderOptions::at_dpi(72.0));
    let hinted = page.render(&hinted_at_72());
    for (drawn, what) in [(&unhinted, "unhinted"), (&hinted, "hinted")] {
        assert!(
            drawn.warnings.is_empty(),
            "the sans text page draws cleanly {what}: {:?}",
            drawn.warnings
        );
        assert!(
            inked(drawn) > 10_000,
            "the sans text page inks its glyphs {what}: {} pixels",
            inked(drawn)
        );
    }
    #[cfg(not(tinker_planning_baseline))]
    assert!(
        hinted.data != unhinted.data,
        "the face's instructions fit the page's glyphs at 9 pixels an em"
    );
    page
}

/// The square of 256 pixels in the middle of an A4 page at 300 dpi
/// (2480 × 3509), which the culled row draws (RC-12.7a).
#[cfg(not(tinker_planning_baseline))]
const MIDDLE_SQUARE: tinker_pdf::PixelRegion = tinker_pdf::PixelRegion {
    x: 1112,
    y: 1626,
    width: 256,
    height: 256,
};

/// 300 dpi culled to [`MIDDLE_SQUARE`] (RC-12.7a,
/// `docs/design/render-controls.md`, "Culling to rectangles").
#[cfg(not(tinker_planning_baseline))]
fn culled_at_300() -> RenderOptions {
    RenderOptions {
        cull_to: Some(vec![MIDDLE_SQUARE]),
        ..RenderOptions::at_dpi(300.0)
    }
}

/// The planning baseline culls nothing: its arm draws the whole render in
/// its place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn culled_at_300() -> RenderOptions {
    RenderOptions::at_dpi(300.0)
}

/// 300 dpi laid out, every image its placeholder and none decoded (RC-12.7a,
/// `docs/design/render-controls.md`, "Images a layout-only pass does not
/// decode").
#[cfg(not(tinker_planning_baseline))]
fn laid_out_at_300() -> RenderOptions {
    RenderOptions {
        layout_only: true,
        ..RenderOptions::at_dpi(300.0)
    }
}

/// The planning baseline has no layout-only render: its arm draws the whole
/// render in its place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn laid_out_at_300() -> RenderOptions {
    RenderOptions::at_dpi(300.0)
}

/// `page`'s command stream, written (`Page::command_stream`): what the
/// stream write row times.
#[cfg(not(tinker_planning_baseline))]
fn written_stream(page: &Page) -> Vec<u8> {
    page.command_stream()
}

/// The planning baseline has no command stream: its arm renders the page at
/// 150 dpi in the write's place, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn written_stream(page: &Page) -> Bitmap {
    page.render(&RenderOptions::at_dpi(150.0))
}

/// `page`'s command stream, written and parsed, held before a stream row's
/// runs to read back to the bytes it was written as, to be the page's, and to
/// draw at 150 dpi the page's own render, pixel for pixel and warning for
/// warning — so what is timed is a stream that is the page.
#[cfg(not(tinker_planning_baseline))]
fn parsed_stream(page: &Page, what: &str) -> CommandStream {
    let bytes = written_stream(page);
    let stream = CommandStream::parse(&bytes)
        .unwrap_or_else(|error| panic!("{what}: the stream does not read: {error}"));
    assert!(
        stream.to_bytes() == bytes,
        "{what}: the stream reads back to the bytes it was written as"
    );
    assert_eq!(stream.page_index(), 0, "{what}: the stream is the page's");
    let options = RenderOptions::at_dpi(150.0);
    let direct = page.render(&options);
    let replayed = stream.render(&options);
    assert_eq!(
        (replayed.width, replayed.height, replayed.format),
        (direct.width, direct.height, direct.format),
        "{what}: the stream draws the page's bitmap"
    );
    assert!(
        replayed.data == direct.data,
        "{what}: the stream draws the page's pixels"
    );
    assert_eq!(
        replayed.warnings, direct.warnings,
        "{what}: the stream reports what the page does"
    );
    stream
}

/// What a coverage row renders (RC-11.7a): graphics at 0 bits under a rule,
/// or one class at a level, the other anti-aliased.
#[derive(Clone, Copy)]
#[cfg_attr(tinker_planning_baseline, allow(dead_code))]
enum Coverage {
    /// Graphics at 0 bits under the centre rule.
    Centre,
    /// Graphics at 0 bits under the any-part rule.
    AnyPart,
    /// Graphics at this many bits.
    Graphics(u8),
    /// Text at this many bits.
    Text(u8),
}

/// 150 dpi under `coverage`.
#[cfg(not(tinker_planning_baseline))]
fn coverage_at_150(coverage: Coverage) -> RenderOptions {
    let at = RenderOptions::at_dpi(150.0);
    match coverage {
        Coverage::Centre => RenderOptions {
            graphics_bits: 0,
            hard_edge: HardEdge::Centre,
            ..at
        },
        Coverage::AnyPart => RenderOptions {
            graphics_bits: 0,
            hard_edge: HardEdge::AnyPart,
            ..at
        },
        Coverage::Graphics(bits) => RenderOptions {
            graphics_bits: bits,
            ..at
        },
        Coverage::Text(bits) => RenderOptions {
            text_bits: bits,
            ..at
        },
    }
}

/// The planning baseline has no levels or rules: its arm draws the default
/// render in their place, the operation the gate pairs each row with.
#[cfg(tinker_planning_baseline)]
fn coverage_at_150(_coverage: Coverage) -> RenderOptions {
    RenderOptions::at_dpi(150.0)
}

/// Before its runs, a coverage row's render holds the page the default
/// render holds: its size, no warning and about its ink.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_page(page: &Page, options: &RenderOptions, what: &str) {
    let default = page.render(&RenderOptions::at_dpi(150.0));
    let drawn = page.render(options);
    assert_eq!(
        (drawn.width, drawn.height),
        (default.width, default.height),
        "{what}"
    );
    assert!(drawn.warnings.is_empty(), "{what}: {:?}", drawn.warnings);
    assert!(
        inked(&drawn) * 2 > inked(&default),
        "{what} inks {} pixels where the default render inks {}",
        inked(&drawn),
        inked(&default)
    );
}

/// `page` at `dpi`, `times` times: the unit is every bitmap's pixels.
fn renders(page: &Page, dpi: f64, times: u64) -> Per {
    let bitmap = page.render(&RenderOptions::at_dpi(dpi));
    match support::pixels(&bitmap) {
        Per::Pixels(pixels) => Per::Pixels(pixels * times),
        other => other,
    }
}

/// A page of text in a font it does not embed, `bytes`, opened with
/// Liberation Sans Regular as the host's provider and the document's metric
/// matching `on` — off in the planning baseline, which has none — and its
/// page: held before it is timed to draw through the face, reporting nothing
/// and inking its glyphs, and, on, to draw otherwise than the page off does.
fn substituted_page(bytes: &[u8], on: bool) -> Page {
    let provider: Arc<dyn FontProvider> = Arc::new(SimpleFontProvider::new(inputs::liberation(
        "LiberationSans-Regular.ttf",
    )));
    let opened = |matching: bool| {
        let doc = Document::open(bytes.to_vec())
            .expect("the substituted text page opens")
            .with_fonts(Arc::clone(&provider));
        #[cfg(not(tinker_planning_baseline))]
        let doc = doc.with_metric_matching(matching);
        #[cfg(tinker_planning_baseline)]
        let _ = matching;
        doc.page(0).expect("a page")
    };
    let page = opened(on);
    let drawn = page.render(&RenderOptions::at_dpi(150.0));
    assert!(
        !drawn.warnings.contains(&RenderWarning::UnreadableFont),
        "the substituted text page draws through the face: {:?}",
        drawn.warnings
    );
    assert!(
        inked(&drawn) > 50_000,
        "the substituted text page inks its glyphs: {} pixels",
        inked(&drawn)
    );
    #[cfg(not(tinker_planning_baseline))]
    if on {
        let off = opened(false).render(&RenderOptions::at_dpi(150.0));
        assert!(
            drawn.data != off.data,
            "metric matching changes what the substituted text page draws"
        );
    }
    page
}

/// A coverage row of the 250-path page: the page, held to its default
/// render before the runs, and its render at 150 dpi under `coverage`, an
/// iteration a render.
fn paths_under(op: &mut support::Op<'_>, coverage: Coverage, what: &str) {
    let many_page = Document::open(stored("paths-250.pdf", || inputs::paths(250)))
        .expect("the paths open")
        .page(0)
        .expect("a page");
    let options = coverage_at_150(coverage);
    #[cfg(not(tinker_planning_baseline))]
    holds_the_page(&many_page, &options, what);
    #[cfg(tinker_planning_baseline)]
    let _ = what;
    op.per(renders(&many_page, 150.0, 1));
    op.iter(move || black_box(many_page.render(&options)));
}

/// The budget MS-04's second render states, at open
/// (`docs/design/performance.md`, P-16, "MS-05's reading, and a stated
/// budget"): room for everything the quarter-size JPEG page's renders compute
/// — its JPEG at full size, 620 by 877 samples, and the frame beside it — and
/// for its parsed objects, so nothing the second render asks has left.
#[cfg(not(tinker_planning_baseline))]
const SECOND_RENDER_BUDGET: u64 = 64 << 20;

/// `bytes` opened under the second render's budget, stated at open, so that
/// the document keeps what its renders compute across them.
#[cfg(not(tinker_planning_baseline))]
fn under_the_budget(bytes: Vec<u8>) -> Document {
    Document::open_with(
        bytes,
        &OpenOptions::default().with_cache_limits(CacheLimits::new(SECOND_RENDER_BUDGET)),
    )
    .expect("the page opens")
}

/// The planning baseline keeps nothing past a render: its arm opens the page
/// as it is, and its second render decodes everything again.
#[cfg(tinker_planning_baseline)]
fn under_the_budget(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("the page opens")
}

/// Before its runs, the second render is held to what it times: drawn after
/// the page's render at 150 dpi under the budget, it decodes no image and
/// misses nothing the document keeps, and it draws what a first render of
/// the page at 300 dpi draws, byte for byte, saying nothing.
#[cfg(not(tinker_planning_baseline))]
fn served_by_the_cache(bytes: &[u8]) {
    let page = under_the_budget(bytes.to_vec()).page(0).expect("a page");
    black_box(page.render(&RenderOptions::at_dpi(150.0)));
    let second = page.render(&RenderOptions {
        stats: true,
        ..RenderOptions::at_dpi(300.0)
    });
    let stats = second.stats.expect("a counted render hands its stats back");
    assert_eq!(
        (stats.images_decoded, stats.cache_misses),
        (0, 0),
        "the second render is served by the document's cache: {stats:?}"
    );
    assert!(stats.cache_hits > 0, "it found what it draws: {stats:?}");
    assert!(
        second.warnings.is_empty(),
        "the page draws cleanly: {:?}",
        second.warnings
    );
    let first = Document::open(bytes.to_vec())
        .expect("the page opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::at_dpi(300.0));
    assert!(
        second.data == first.data,
        "the second render draws the page a first render draws"
    );
}

/// One of the fixtures committed under `fuzz/corpus/render_page/`, opened.
fn fixture(name: &str) -> Document {
    let bytes = inputs::store().bytes(name, || inputs::render_fixture(name));
    Document::open(bytes).expect("the fixture opens")
}

/// The input `name`, stored as `generate` writes it.
fn stored(name: &str, generate: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
    inputs::store().bytes(name, generate)
}

/// How many of a bitmap's pixels are not white paper.
fn inked(bitmap: &Bitmap) -> usize {
    let n = bitmap.components();
    bitmap
        .data
        .chunks(bitmap.stride)
        .flat_map(|row| row.chunks(n).take(bitmap.width as usize))
        .filter(|pixel| pixel.iter().take(3).any(|&v| v < 128))
        .count()
}

/// How many of a bitmap's pixels are a colour rather than a grey: their
/// largest and smallest channels a quarter of the range apart or more.
#[cfg(not(tinker_planning_baseline))]
fn coloured(bitmap: &Bitmap) -> usize {
    let n = bitmap.components();
    bitmap
        .data
        .chunks(bitmap.stride)
        .flat_map(|row| row.chunks(n).take(bitmap.width as usize))
        .filter(|pixel| {
            let channels = &pixel[..3];
            let most = channels.iter().max().copied().unwrap_or(0);
            let least = channels.iter().min().copied().unwrap_or(0);
            most - least >= 64
        })
        .count()
}

/// The name the page of colour glyphs is stored under. The planning
/// baseline's arm of `support::colour` writes the same lines in the face's
/// outlines, so its page is stored under a name of its own, and no build of
/// a paired run reads another build's page.
#[cfg(not(tinker_planning_baseline))]
const COLOUR_PAGE: &str = "colour-glyphs-page.pdf";
#[cfg(tinker_planning_baseline)]
const COLOUR_PAGE: &str = "colour-glyphs-page-in-outlines.pdf";

/// The page of colour glyphs, written from the face's own generator and held
/// before it is timed: its text its lines, drawn at 150 dpi with no warning
/// and its glyphs inked — in the head, in colour.
fn colour_glyphs_page() -> Page {
    let lines = inputs::colour_lines();
    let bytes = stored(COLOUR_PAGE, || {
        colour::colour_page(&inputs::colour_face(), &lines)
    });
    colour::holds_its_lines(&bytes, &lines);
    let page = Document::open(bytes)
        .expect("the page of colour glyphs opens")
        .page(0)
        .expect("a page");
    let drawn = page.render(&RenderOptions::at_dpi(150.0));
    assert!(
        drawn.warnings.is_empty(),
        "the page of colour glyphs draws cleanly: {:?}",
        drawn.warnings
    );
    assert!(
        inked(&drawn) > 100_000,
        "the page inks its glyphs: {} pixels",
        inked(&drawn)
    );
    #[cfg(not(tinker_planning_baseline))]
    assert!(
        coloured(&drawn) * 4 > inked(&drawn),
        "its glyphs are drawn in colour: {} of {} inked pixels",
        coloured(&drawn),
        inked(&drawn)
    );
    page
}

/// `bytes`' first page, its one image decoded whole by `codec` and drawn
/// with no image reported damaged or unsupported.
fn image_page(bytes: Vec<u8>, codec: SampleCodec) -> Page {
    let page = Document::open(bytes)
        .expect("the image page opens")
        .page(0)
        .expect("a page");
    let images = page.images();
    assert_eq!(images.len(), 1, "one image");
    assert_eq!(images[0].codec, codec, "the image is the codec's");
    assert_eq!(images[0].refused, None, "the image decodes");
    let drawn = page.render(&RenderOptions::at_dpi(72.0));
    assert!(
        !drawn.warnings.iter().any(|w| matches!(
            w,
            RenderWarning::UnsupportedImage { .. } | RenderWarning::DamagedImage { .. }
        )),
        "the image drew: {:?}",
        drawn.warnings
    );
    page
}

/// The intents page draws each column in its own intent: its four columns'
/// fills, images and shadings are four colours each, and nothing is reported
/// unsupported, damaged or repaired, so the operation times four intents'
/// work and not one intent's four times.
#[cfg(not(tinker_planning_baseline))]
fn four_intents(page: &Page) {
    let drawn = page.render(&RenderOptions::at_dpi(72.0));
    assert!(
        drawn.warnings.is_empty(),
        "the intents page draws cleanly: {:?}",
        drawn.warnings
    );
    let n = drawn.components();
    let colour = |x: u32, y: u32| {
        let at = y as usize * drawn.stride + x as usize * n;
        drawn.data[at..at + 3].to_vec()
    };
    // The fill's, the image's and the shading's rows at 72 dpi, the page 842
    // points tall and each column 148.75 wide.
    for (row, what) in [(141u32, "fill"), (421, "image"), (701, "shading")] {
        let colours: Vec<Vec<u8>> = (0..4u32)
            .map(|column| colour((148.75 * f64::from(column) + 74.0) as u32, row))
            .collect();
        for first in 0..4 {
            for second in first + 1..4 {
                assert_ne!(
                    colours[first], colours[second],
                    "the {what}s of columns {first} and {second} are one colour"
                );
            }
        }
    }
}

/// The planning baseline reads no intent and draws every column alike.
#[cfg(tinker_planning_baseline)]
fn four_intents(_page: &Page) {}

/// Before its runs, the CJK page is held to what its operations time: drawn
/// at 150 dpi it reports nothing and inks its glyphs, so a build whose face
/// did not answer cannot time a page of `.notdef`s, or of nothing.
#[cfg(feature = "cjk-fonts")]
fn drawn_through_the_bundled_face(page: &Page) {
    let drawn = page.render(&RenderOptions::at_dpi(150.0));
    assert!(
        drawn.warnings.is_empty(),
        "the CJK page draws through the bundled face: {:?}",
        drawn.warnings
    );
    assert!(
        inked(&drawn) > 50_000,
        "the CJK page inks its glyphs: {} pixels",
        inked(&drawn)
    );
}

/// The version 5 image page (`inputs::v5_page`), its one image decoded whole,
/// held before it is timed to draw its picture through its profile: unlike
/// the same samples as `/DeviceRGB`, which is how a picture whose profile the
/// parser refused draws, so the operation times a version 5 conversion and
/// not a copy.
#[cfg(not(tinker_planning_baseline))]
fn v5_image_page() -> Page {
    let page = image_page(
        stored("v5-quarter.pdf", || inputs::v5_page(4, true)),
        SampleCodec::Stream,
    );
    let drawn = page.render(&RenderOptions::at_dpi(72.0));
    let device = Document::open(inputs::v5_page(4, false))
        .expect("the device twin opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::at_dpi(72.0));
    assert_eq!(
        (drawn.width, drawn.height),
        (device.width, device.height),
        "the page and its device twin are one size"
    );
    assert!(
        drawn.data != device.data,
        "the version 5 page draws its picture through its profile, not as /DeviceRGB \
         draws the samples"
    );
    page
}

/// The planning baseline reads no version 5 profile: its arm draws the CMYK
/// page, its own ICC image of the same samples' size, in the v5 page's
/// place, the operation the pair is held against.
#[cfg(tinker_planning_baseline)]
fn v5_image_page() -> Page {
    image_page(
        stored("cmyk-quarter.pdf", || inputs::cmyk_page(4)),
        SampleCodec::Stream,
    )
}

/// `page`'s plates at `dpi`, every colorant a plate of its own
/// (`Page::separations` under the default plan): what the separations rows
/// time.
#[cfg(not(tinker_planning_baseline))]
fn plates_at(page: &Page, dpi: f64) -> Separations {
    page.separations(&SeparationOptions {
        render: RenderOptions::at_dpi(dpi),
        ..SeparationOptions::default()
    })
}

/// The planning baseline has no separations: its arm draws the page as its
/// process inks, `CmykA8`, in their place — the plates of the four process
/// colorants that revision can draw.
#[cfg(tinker_planning_baseline)]
fn plates_at(page: &Page, dpi: f64) -> Bitmap {
    page.render(&RenderOptions {
        format: PixelFormat::CmykA8,
        allow_cmyk: true,
        ..RenderOptions::at_dpi(dpi)
    })
}

/// Before its runs, a separations row's page is held to the plates it
/// times: `plates` of them, every one holding ink, and no warning — so a
/// page whose spots fell back to their alternates, or whose plates were
/// capped, is not what gets timed.
#[cfg(not(tinker_planning_baseline))]
fn holds_its_plates(page: &Page, dpi: f64, plates: usize, what: &str) {
    let drawn = plates_at(page, dpi);
    assert!(
        drawn.warnings.is_empty(),
        "{what} draws its plates cleanly: {:?}",
        drawn.warnings
    );
    assert_eq!(drawn.plates.len(), plates, "{what}: its plates");
    assert!(
        drawn
            .plates
            .iter()
            .all(|plate| plate.tints.iter().any(|tint| *tint != 0)),
        "{what}: every plate holds ink"
    );
}

/// What the four-band operation draws from: the page's display list, kept,
/// which the facade draws in bands on the engine's pool — the retained list
/// tier P times bands over (`docs/design/parallelism.md`).
#[cfg(not(tinker_planning_baseline))]
fn band_source(page: &Page) -> DisplayList {
    page.display_list()
}

/// `list` at `dpi` in four horizontal bands on four threads of the engine's
/// own pool (`DisplayList::render` with `Threads(4)`), written into one
/// bitmap: the page's bytes.
#[cfg(not(tinker_planning_baseline))]
fn in_bands(list: &DisplayList, dpi: f64, _width: u32, _height: u32) -> Vec<u8> {
    list.render(&RenderOptions {
        parallelism: Parallelism::Threads(4),
        ..RenderOptions::at_dpi(dpi)
    })
    .data
}

/// The planning baseline has no bands of its own: its arm draws the page.
#[cfg(tinker_planning_baseline)]
fn band_source(page: &Page) -> Page {
    page.clone()
}

/// The planning baseline has no bands of its own: its arm draws `page` at
/// `dpi` as four horizontal regions, each on a scoped thread of the
/// caller's, and stacks their rows — the caller-thread operation the tier's
/// relation was measured on.
#[cfg(tinker_planning_baseline)]
fn in_bands(page: &Page, dpi: f64, width: u32, height: u32) -> Vec<u8> {
    let band = height.div_ceil(4);
    let bands: Vec<Bitmap> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|at| {
                scope.spawn(move || {
                    let top = band * at;
                    let mut options = RenderOptions::at_dpi(dpi);
                    options.region = Some(PixelRegion::new(
                        0,
                        top,
                        width,
                        band.min(height.saturating_sub(top)),
                    ));
                    page.render(&options)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("a band renders"))
            .collect()
    });
    bands.into_iter().flat_map(|band| band.data).collect()
}

/// The options RC-03's overprint page is timed with: `dpi`, overprint
/// simulated (`docs/design/overprint-separations.md`).
#[cfg(not(tinker_planning_baseline))]
fn overprinting(dpi: f64) -> RenderOptions {
    RenderOptions {
        simulate_overprint: true,
        ..RenderOptions::at_dpi(dpi)
    }
}

/// The planning baseline simulates no overprint: its arm draws the page
/// plain.
#[cfg(tinker_planning_baseline)]
fn overprinting(dpi: f64) -> RenderOptions {
    RenderOptions::at_dpi(dpi)
}

/// The options RC-05's proofed row is timed with: `dpi`, through the LUT
/// CMYK proof profile the soft-proofing tests draw through
/// (`docs/design/icc.md`, "Soft proofing (RC-05)").
#[cfg(not(tinker_planning_baseline))]
fn proofing(dpi: f64) -> RenderOptions {
    let proof = tinker_pdf::SoftProof::new(
        &inputs::cmyk_proof_profile(),
        tinker_pdf::ProofDisplay::Relative,
    )
    .expect("the proof profile makes a proof");
    RenderOptions {
        proof: Some(proof),
        ..RenderOptions::at_dpi(dpi)
    }
}

/// The planning baseline proofs nothing: its arm draws the page plain.
#[cfg(tinker_planning_baseline)]
fn proofing(dpi: f64) -> RenderOptions {
    RenderOptions::at_dpi(dpi)
}

/// The options RC-06.7a's blue-first row is timed with: `dpi`, handed back
/// as `Bgra8` (`docs/design/output-pixel-models.md`).
#[cfg(not(tinker_planning_baseline))]
fn blue_first(dpi: f64) -> RenderOptions {
    RenderOptions {
        format: tinker_pdf::PixelFormat::Bgra8,
        ..RenderOptions::at_dpi(dpi)
    }
}

/// The planning baseline has no blue-first order: its arm draws the page
/// as `Rgba8`.
#[cfg(tinker_planning_baseline)]
fn blue_first(dpi: f64) -> RenderOptions {
    RenderOptions::at_dpi(dpi)
}

/// The options RC-07.16a's rows are timed with: `dpi`, handed back at sixteen
/// bits a component in the default format's order
/// (`docs/design/sixteen-bit.md`).
#[cfg(not(tinker_planning_baseline))]
fn sixteen_bits(dpi: f64) -> RenderOptions {
    let options = RenderOptions::at_dpi(dpi);
    RenderOptions {
        format: options.format.wide(),
        ..options
    }
}

/// The planning baseline has no 16-bit format: its arm draws the page at
/// eight bits.
#[cfg(tinker_planning_baseline)]
fn sixteen_bits(dpi: f64) -> RenderOptions {
    RenderOptions::at_dpi(dpi)
}

/// The options RC-06.7a's destination row is timed with: `dpi`, handed back
/// through the LUT CMYK profile the soft-proofing tests draw through, as an
/// ICC destination (`docs/design/output-pixel-models.md`, "A destination").
#[cfg(not(tinker_planning_baseline))]
fn to_destination(dpi: f64) -> RenderOptions {
    let destination = tinker_pdf::IccDestination::new(&inputs::cmyk_proof_profile())
        .expect("the proof profile makes a destination");
    RenderOptions {
        destination: Some(destination),
        ..RenderOptions::at_dpi(dpi)
    }
}

/// The planning baseline has no destination: its arm draws the page plain.
#[cfg(tinker_planning_baseline)]
fn to_destination(dpi: f64) -> RenderOptions {
    RenderOptions::at_dpi(dpi)
}

/// RC-06.7a's 1-bit rows: `page` at `dpi` screened by ordered dither where
/// `dither` and by error diffusion where not, its packed rows.
#[cfg(not(tinker_planning_baseline))]
fn screened(page: &Page, dpi: f64, dither: bool) -> Vec<u8> {
    let screening = if dither {
        tinker_pdf::Screening::OrderedDither
    } else {
        tinker_pdf::Screening::ErrorDiffusion
    };
    page.render_bilevel(&RenderOptions::at_dpi(dpi), screening)
        .data
}

/// The planning baseline renders no page to one bit: its arm draws the page
/// plain.
#[cfg(tinker_planning_baseline)]
fn screened(page: &Page, dpi: f64, _dither: bool) -> Vec<u8> {
    page.render(&RenderOptions::at_dpi(dpi)).data
}

/// RC-08.12a's halftone rows: `page` at `dpi` screened by the halftones
/// its graphics states set (`Screening::Halftones`), the default screen
/// where it sets none, its packed rows.
#[cfg(not(tinker_planning_baseline))]
fn halftoned(page: &Page, dpi: f64) -> Vec<u8> {
    page.render_bilevel(
        &RenderOptions::at_dpi(dpi),
        tinker_pdf::Screening::Halftones,
    )
    .data
}

/// The planning baseline screens by no halftone: its arm draws the page
/// plain.
#[cfg(tinker_planning_baseline)]
fn halftoned(page: &Page, dpi: f64) -> Vec<u8> {
    page.render(&RenderOptions::at_dpi(dpi)).data
}

/// An RC-08.12a halftone row: `page` at 150 dpi screened by its halftones, an
/// iteration a render, held before it is timed to screen to black bits and
/// white ones.
fn halftoned_row(op: &mut support::Op<'_>, page: Page) {
    #[cfg(not(tinker_planning_baseline))]
    {
        let bits = halftoned(&page, 150.0);
        let black: u64 = bits.iter().map(|byte| u64::from(byte.count_ones())).sum();
        assert!(
            black > 0 && black < bits.len() as u64 * 8,
            "the page screens to black bits and white ones"
        );
    }
    op.per(renders(&page, 150.0, 1));
    op.iter(move || black_box(halftoned(&page, 150.0)));
}

/// An RC-06.7a 1-bit row: `page` at 300 dpi screened by ordered dither
/// where `dither` and by error diffusion where not, an iteration a render,
/// held before it is timed to screen to black bits and white ones.
fn screened_row(op: &mut support::Op<'_>, page: Page, dither: bool) {
    #[cfg(not(tinker_planning_baseline))]
    {
        let bits = screened(&page, 300.0, dither);
        let black: u64 = bits.iter().map(|byte| u64::from(byte.count_ones())).sum();
        assert!(
            black > 0 && black < bits.len() as u64 * 8,
            "the page screens to black bits and white ones"
        );
    }
    op.per(renders(&page, 300.0, 1));
    op.iter(move || black_box(screened(&page, 300.0, dither)));
}

/// RC-16.6a's banded row: `page` at 300 dpi rendered in bands of 256 rows
/// into a `PngSink`, each band handed to the PNG writer as it is drawn, and
/// the file it wrote.
#[cfg(not(tinker_planning_baseline))]
fn banded_png(page: &Page) -> Option<Vec<u8>> {
    let mut sink = tinker_pdf::PngSink::new(Vec::new());
    page.render_into(&RenderOptions::at_dpi(300.0), 256, &mut sink)
        .ok()?;
    Some(sink.into_inner())
}

/// The planning baseline renders no page in bands: its arm renders the page
/// whole and writes its PNG, the work the banded row is paired with.
#[cfg(tinker_planning_baseline)]
fn banded_png(page: &Page) -> Option<Vec<u8>> {
    page.render(&RenderOptions::at_dpi(300.0)).to_png()
}

/// The size `bytes`' first page renders to at `dpi`, which `tpdf render`
/// writes its PNG at.
fn rendered_size(bytes: &[u8], dpi: f64) -> (u32, u32) {
    let bitmap = Document::open(bytes.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::at_dpi(dpi));
    (bitmap.width, bitmap.height)
}

/// What a change of the annotated text page hands back: the update appended
/// and the document reopened over it (`write::Appended`), which patches a
/// page of it.
#[cfg(not(tinker_planning_baseline))]
type Changed = write::Appended;

/// The planning baseline has no edit-and-reopen door: its arm's change is
/// the document opened again from the incremental save.
#[cfg(tinker_planning_baseline)]
type Changed = Document;

/// `annotated` with its square's appearance, `form`, replaced by `grey`'s,
/// appended through the facade's edit-and-reopen door (`write::append`).
#[cfg(not(tinker_planning_baseline))]
fn change(annotated: &Document, form: ObjRef, grey: f64) -> Changed {
    let mut editor = annotated.editor();
    editor.put_stream(form, inputs::square_appearance(annotated, grey));
    write::append(annotated, &editor, &AppendOptions::default()).expect("the update reopens")
}

/// The planning baseline's change: saved as an incremental update and the
/// bytes opened, which reads the file whole.
#[cfg(tinker_planning_baseline)]
fn change(annotated: &Document, form: ObjRef, grey: f64) -> Changed {
    let mut editor = annotated.editor();
    editor.put_stream(form, inputs::square_appearance(annotated, grey));
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    Document::open(bytes).expect("the update reopens")
}

/// The document a change made.
#[cfg(not(tinker_planning_baseline))]
fn changed_document(changed: &Changed) -> &Document {
    &changed.document
}

/// The document a change made: the planning baseline's change is one.
#[cfg(tinker_planning_baseline)]
fn changed_document(changed: &Changed) -> &Document {
    changed
}

/// The changed page drawn again over `bitmap`, its render before the
/// change: patched in place by the rectangle the change made
/// (`Appended::patch`), so no other bitmap is drawn.
#[cfg(not(tinker_planning_baseline))]
fn redraw(changed: &Changed, bitmap: &mut Bitmap, options: &RenderOptions) -> Option<Bitmap> {
    black_box(changed.patch(0, bitmap, options));
    None
}

/// The planning baseline cannot patch a page: its arm draws the changed page
/// whole, leaving the bitmap before the change as it was.
#[cfg(tinker_planning_baseline)]
fn redraw(changed: &Changed, _before: &mut Bitmap, options: &RenderOptions) -> Option<Bitmap> {
    Some(changed.page(0).expect("a page").render(options))
}

fn render(c: &mut Criterion) {
    let page = LazyCell::new(|| {
        Document::open(stored("three-pages.pdf", inputs::three_pages))
            .expect("it opens")
            .page(0)
            .expect("a page")
    });
    let shaded_page = LazyCell::new(|| {
        Document::open(stored("axial.pdf", inputs::axial))
            .expect("it opens")
            .page(0)
            .expect("a page")
    });
    let shaded_half = LazyCell::new(|| {
        Document::open(stored("axial-half.pdf", || inputs::axial_part(2)))
            .expect("it opens")
            .page(0)
            .expect("a page")
    });

    // The dense page embeds its face, so unlike the seven's text page every
    // glyph is an outline the rasteriser fills.
    let text_page = LazyCell::new(|| {
        let text_page = Document::open(stored("dense-1.pdf", || inputs::dense(1, 0)))
            .expect("the text page opens")
            .page(0)
            .expect("a page");
        let drawn = text_page.render(&RenderOptions::at_dpi(150.0));
        assert!(
            !drawn.warnings.contains(&RenderWarning::UnreadableFont),
            "the text page's face is read: {:?}",
            drawn.warnings
        );
        assert!(
            inked(&drawn) > 50_000,
            "the text page inks its glyphs: {} pixels",
            inked(&drawn)
        );
        text_page
    });
    let paths_page = |count: usize| {
        Document::open(stored(&format!("paths-{count}.pdf"), || {
            inputs::paths(count)
        }))
        .expect("the paths open")
        .page(0)
        .expect("a page")
    };
    let mesh_page = LazyCell::new(|| fixture("mesh-shadings.pdf").page(0).expect("a page"));
    let eight = LazyCell::new(|| {
        let eight = Document::open(stored("dense-half-8.pdf", || inputs::dense_part(8, 0, 2)))
            .expect("the dense pages open");
        assert_eq!(every_page_on(&eight, 150.0, 4), 8, "every page draws");
        eight
    });
    // Written from the dense page's own generator, not from the stored one,
    // so a process timing one of its operations writes its own input alone.
    let annotated = LazyCell::new(|| {
        Document::open(stored("dense-1-annotated.pdf", || {
            inputs::annotated(&inputs::dense(1, 0))
        }))
        .expect("the annotated page")
    });
    let jpeg_quarter_bytes =
        LazyCell::new(|| stored("jpeg-quarter.pdf", || inputs::jpeg_page_part(4)));
    let jpeg_quarter = LazyCell::new(|| image_page(jpeg_quarter_bytes.clone(), SampleCodec::Dct));
    let half_text = LazyCell::new(|| stored("dense-half-1.pdf", || inputs::dense_part(1, 0, 2)));
    let quarter_text =
        LazyCell::new(|| stored("dense-quarter-1.pdf", || inputs::dense_part(1, 0, 4)));
    let quarter_eight =
        LazyCell::new(|| stored("dense-quarter-8.pdf", || inputs::dense_part(8, 0, 4)));
    let half_pdf = LazyCell::new(|| inputs::store().file("dense-half-1.pdf", || half_text.clone()));
    let quarter_pdf =
        LazyCell::new(|| inputs::store().file("dense-quarter-1.pdf", || quarter_text.clone()));
    let eight_pdf =
        LazyCell::new(|| inputs::store().file("dense-quarter-8.pdf", || quarter_eight.clone()));
    #[cfg(feature = "cjk-fonts")]
    let cjk_bytes = LazyCell::new(|| stored("cjk.pdf", inputs::cjk_page));
    #[cfg(feature = "cjk-fonts")]
    let cjk_pdf = LazyCell::new(|| inputs::store().file("cjk.pdf", || cjk_bytes.clone()));

    let substituted_bytes = LazyCell::new(|| stored("producer-1.pdf", || inputs::producer(1)));
    let bold_italic_bytes = LazyCell::new(|| stored("bold-italic-1.pdf", inputs::bold_italic_page));

    let mut group = Group::new(c, "render");

    // No glyph of this page is drawn in the default build: see
    // `inputs::triangles`.
    group.operation("render text at 150 dpi", |op| {
        op.per(support::pixels(&page.render(&RenderOptions::at_dpi(150.0))));
        op.iter(|| black_box(page.render(&RenderOptions::at_dpi(150.0))));
    });

    group.operation("render a full-page axial shading at 150 dpi", |op| {
        op.per(support::pixels(
            &shaded_page.render(&RenderOptions::at_dpi(150.0)),
        ));
        op.iter(|| black_box(shaded_page.render(&RenderOptions::at_dpi(150.0))));
    });

    group.operation("fill 300 anti-aliased paths at 150 dpi", |op| {
        let paths_page = Document::open(stored("triangles.pdf", inputs::triangles))
            .expect("it opens")
            .page(0)
            .expect("a page");
        op.per(support::pixels(
            &paths_page.render(&RenderOptions::at_dpi(150.0)),
        ));
        op.iter(move || black_box(paths_page.render(&RenderOptions::at_dpi(150.0))));
    });

    // ---- the text page, its glyphs drawn ---------------------------------

    group.operation("the text page at 72 dpi", |op| {
        op.per(renders(&text_page, 72.0, 2));
        op.iter(|| {
            for _ in 0..2 {
                black_box(text_page.render(&RenderOptions::at_dpi(72.0)));
            }
        });
    });
    group.operation("the text page at 150 dpi", |op| {
        op.per(renders(&text_page, 150.0, 2));
        op.iter(|| {
            for _ in 0..2 {
                black_box(text_page.render(&RenderOptions::at_dpi(150.0)));
            }
        });
    });
    group.operation("the text page at 300 dpi", |op| {
        op.per(renders(&text_page, 300.0, 1));
        op.iter(|| black_box(text_page.render(&RenderOptions::at_dpi(300.0))));
    });
    // RC-12.7a: the 300-dpi text page culled to a square of 256 pixels in
    // its middle, beside its whole render, which the planning baseline's arm
    // draws in its place: every call interpreted, and only those reaching the
    // square painted, two renders an iteration.
    group.operation("the 300-dpi text page culled to a 256-pixel square", |op| {
        let text_page: &Page = &text_page;
        let options = culled_at_300();
        #[cfg(not(tinker_planning_baseline))]
        {
            let whole = text_page.render(&RenderOptions::at_dpi(300.0));
            let culled = text_page.render(&options);
            assert_eq!((culled.width, culled.height), (whole.width, whole.height));
            assert!(culled.warnings.is_empty(), "{:?}", culled.warnings);
            let n = whole.components();
            let square = |bitmap: &Bitmap| -> Vec<u8> {
                (MIDDLE_SQUARE.y..MIDDLE_SQUARE.y + MIDDLE_SQUARE.height)
                    .flat_map(|y| {
                        let at = y as usize * bitmap.stride + MIDDLE_SQUARE.x as usize * n;
                        bitmap.data[at..at + MIDDLE_SQUARE.width as usize * n].to_vec()
                    })
                    .collect()
            };
            let dark = |bytes: &[u8]| {
                bytes
                    .chunks_exact(n)
                    .filter(|pixel| pixel.iter().take(3).any(|&v| v < 128))
                    .count()
            };
            assert!(
                square(&culled) == square(&whole) && dark(&square(&whole)) > 0,
                "the culled render is the page inside the square, which holds text"
            );
            assert!(
                inked(&culled) * 10 < inked(&whole),
                "the culled render paints little outside the square"
            );
        }
        op.per(renders(text_page, 300.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(text_page.render(&options));
            }
        });
    });
    group.operation("record the text page's display list", |op| {
        op.per(Per::Pages(5));
        op.iter(|| {
            for _ in 0..5 {
                black_box(text_page.display_list());
            }
        });
    });

    // ---- the bitmap toolbox and forced colours ---------------------------

    // The text page's 150-dpi render, drawn once untimed and scaled a call an
    // iteration. The unit is the render's pixels, which the planning
    // baseline's arm renders in the scale's place.
    let at_150 = LazyCell::new(|| text_page.render(&RenderOptions::at_dpi(150.0)));
    group.operation("the 150-dpi text page scaled to a half", |op| {
        let (text_page, at_150): (&Page, &Bitmap) = (&text_page, &at_150);
        let (width, height) = (at_150.width / 2, at_150.height / 2);
        #[cfg(not(tinker_planning_baseline))]
        {
            let half = scaled(text_page, at_150, width, height);
            assert_eq!(
                (half.width, half.height),
                (width, height),
                "a half each way"
            );
            assert!(inked(&half) > 10_000, "the glyphs survive the scale");
        }
        op.per(support::pixels(at_150));
        op.iter(move || black_box(scaled(text_page, at_150, width, height)));
    });
    group.operation("the 150-dpi text page scaled to two thirds", |op| {
        let (text_page, at_150): (&Page, &Bitmap) = (&text_page, &at_150);
        let (width, height) = (at_150.width * 2 / 3, at_150.height * 2 / 3);
        #[cfg(not(tinker_planning_baseline))]
        {
            let smaller = scaled(text_page, at_150, width, height);
            assert_eq!(
                (smaller.width, smaller.height),
                (width, height),
                "two thirds each way"
            );
            assert!(inked(&smaller) > 10_000, "the glyphs survive the scale");
        }
        op.per(support::pixels(at_150));
        op.iter(move || black_box(scaled(text_page, at_150, width, height)));
    });
    // Beside the default render of the same page, which the planning
    // baseline's arm draws in its place: two renders an iteration, as that
    // one makes.
    group.operation(
        "the text page at 150 dpi in forced colours, fill to stroke",
        |op| {
            #[cfg(not(tinker_planning_baseline))]
            {
                let forced = text_page.render(&forced_at_150());
                assert_eq!((forced.width, forced.height), (at_150.width, at_150.height));
                assert!(
                    forced
                        .data
                        .chunks_exact(3)
                        .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]),
                    "black on white is grey"
                );
                assert!(
                    inked(&forced) > 10_000,
                    "the glyphs, still filled, ink the page"
                );
            }
            op.per(renders(&text_page, 150.0, 2));
            op.iter(|| {
                for _ in 0..2 {
                    black_box(text_page.render(&forced_at_150()));
                }
            });
        },
    );

    // The text page beside its default render, which the planning baseline's
    // arm draws in its place: its glyphs' masks at a 4-bit text level, two
    // renders an iteration as that one makes.
    group.operation("the text page at 150 dpi at a 4-bit text level", |op| {
        let text_page: &Page = &text_page;
        let options = coverage_at_150(Coverage::Text(4));
        #[cfg(not(tinker_planning_baseline))]
        holds_the_page(text_page, &options, "the text page at a 4-bit text level");
        op.per(renders(text_page, 150.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(text_page.render(&options));
            }
        });
    });

    // RC-07.16a: the text page beside its default render at sixteen bits a
    // component, two renders an iteration as that one makes; the planning
    // baseline, which has no 16-bit format, draws it at eight.
    group.operation("the text page at 150 dpi at 16 bits", |op| {
        let text_page: &Page = &text_page;
        let options = sixteen_bits(150.0);
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            text_page.render(&options).format.is_wide(),
            "the text page comes back at sixteen bits"
        );
        op.per(renders(text_page, 150.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(text_page.render(&options));
            }
        });
    });

    // RC-15.5a: the text page drawn from its display list, recorded once
    // untimed, in budgets of 256 events with a partial result taken at every
    // pause, a render an iteration, beside its direct render, which the
    // planning baseline's arm draws in its place.
    group.operation("the 150-dpi text page drawn in 256-event steps", |op| {
        let text_page: &Page = &text_page;
        let options = RenderOptions::at_dpi(150.0);
        #[cfg(not(tinker_planning_baseline))]
        let list = {
            let list = text_page.display_list();
            let mut render = list.render_progressively(&options);
            let mut pauses = 0;
            while !render.is_finished() {
                render.step(256);
                pauses += 1;
            }
            assert!(pauses > 4, "the page is drawn in {pauses} steps");
            assert!(
                render.finish().data == text_page.render(&options).data,
                "a progressive render finishes as the direct render"
            );
            list
        };
        op.per(renders(text_page, 150.0, 1));
        #[cfg(not(tinker_planning_baseline))]
        op.iter(move || {
            let mut render = list.render_progressively(&options);
            while !render.is_finished() {
                render.step(256);
                black_box(render.partial());
            }
            black_box(render.finish())
        });
        #[cfg(tinker_planning_baseline)]
        op.iter(move || black_box(text_page.render(&options)));
    });

    // RC-10.7a: the text page beside its grey render, which the planning
    // baseline's arm draws in its place: its glyphs drawn in a panel's RGB
    // stripes, three times the sub-pixels a grey glyph fills and a filter
    // pass, two renders an iteration as that one makes.
    group.operation("the text page at 150 dpi in RGB stripes", |op| {
        let text_page: &Page = &text_page;
        let options = stripes_at_150();
        #[cfg(not(tinker_planning_baseline))]
        {
            holds_the_page(text_page, &options, "the text page in RGB stripes");
            assert!(
                text_page
                    .render(&options)
                    .data
                    .chunks_exact(3)
                    .any(|pixel| pixel[0] != pixel[2]),
                "the text is drawn in stripes"
            );
        }
        op.per(renders(text_page, 150.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(text_page.render(&options));
            }
        });
    });

    // FT-04a.5: the text page beside its default render, which the planning
    // baseline's arm draws in its place: its 9 pt glyphs, 18.75 pixels an em
    // at 150 dpi, each moved outward by the design's amount before it is
    // filled, two renders an iteration as that one makes.
    group.operation("the text page at 150 dpi with stem darkening on", |op| {
        let text_page: &Page = &text_page;
        let options = darkened_at_150();
        #[cfg(not(tinker_planning_baseline))]
        {
            holds_the_page(text_page, &options, "the text page with its stems darkened");
            let default = text_page.render(&RenderOptions::at_dpi(150.0));
            let darkened = text_page.render(&options);
            assert!(
                inked(&darkened) > inked(&default),
                "darkened stems ink more of the page: {} pixels against {}",
                inked(&darkened),
                inked(&default)
            );
        }
        op.per(renders(text_page, 150.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(text_page.render(&options));
            }
        });
    });

    // FT-04b.15: the text page's text in Liberation Sans, a face whose `gasp`
    // asks for grid-fitting at the 9 pixels an em its 9 pt text is drawn at
    // here — the text page's own face, Liberation Serif, asks for none up to
    // 10, so it would draw unhinted — with hinting off and on, two renders an
    // iteration as the text page at 72 dpi makes. On, each render runs the
    // face's `fpgm` and its `prep` once and each of the page's glyphs' own
    // program once; the planning baseline draws the page off in its place.
    let sans_page = LazyCell::new(sans_text_page);
    group.operation("the sans text page at 72 dpi, hinting off", |op| {
        let page: &Page = &sans_page;
        op.per(renders(page, 72.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(page.render(&RenderOptions::at_dpi(72.0)));
            }
        });
    });
    group.operation("the sans text page at 72 dpi, hinting on", |op| {
        let page: &Page = &sans_page;
        let options = hinted_at_72();
        op.per(renders(page, 72.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(page.render(&options));
            }
        });
    });

    // ---- the command stream -----------------------------------------------

    // RC-18's stream of the text page: the page interpreted and written as
    // versioned bytes, with every glyph outline its runs name, two writes an
    // iteration. The unit is the 150-dpi render's pixels, two of them, because
    // the planning baseline, which has no command stream, renders the page at
    // 150 dpi twice in its place: the operation the gate pairs this one with.
    group.operation("write the 150-dpi text page's command stream", |op| {
        let text_page: &Page = &text_page;
        #[cfg(not(tinker_planning_baseline))]
        parsed_stream(text_page, "the text page's command stream");
        op.per(renders(text_page, 150.0, 2));
        op.iter(move || {
            for _ in 0..2 {
                black_box(written_stream(text_page));
            }
        });
    });
    // The same stream, written and parsed once untimed, drawn at 150 dpi
    // (`CommandStream::render`) beside the page's direct render, which the
    // planning baseline's arm draws in its place: two renders an iteration, as
    // that one makes.
    group.operation(
        "the text page at 150 dpi from its parsed command stream",
        |op| {
            let text_page: &Page = &text_page;
            #[cfg(not(tinker_planning_baseline))]
            let source = parsed_stream(text_page, "the text page's parsed command stream");
            #[cfg(tinker_planning_baseline)]
            let source = text_page;
            op.per(renders(text_page, 150.0, 2));
            op.iter(move || {
                for _ in 0..2 {
                    black_box(source.render(&RenderOptions::at_dpi(150.0)));
                }
            });
        },
    );

    // ---- vectors ----------------------------------------------------------

    group.operation("250 paths at 150 dpi", |op| {
        let many_page = paths_page(250);
        op.per(renders(&many_page, 150.0, 1));
        op.iter(move || black_box(many_page.render(&RenderOptions::at_dpi(150.0))));
    });

    // ---- coverage levels and rules ---------------------------------------

    // The 250 paths beside their default render, which the planning
    // baseline's arm draws in each one's place: at 0 bits under the centre
    // rule, which reads one sub-scanline a row; under the any-part rule,
    // which also walks every edge over every row it reaches; and at a 4-bit
    // level, the coverage quantised.
    group.operation("250 paths at 150 dpi under the centre rule", |op| {
        paths_under(op, Coverage::Centre, "the 250 paths under the centre rule");
    });
    group.operation("250 paths at 150 dpi under the any-part rule", |op| {
        paths_under(
            op,
            Coverage::AnyPart,
            "the 250 paths under the any-part rule",
        );
    });
    group.operation("250 paths at 150 dpi at a 4-bit graphics level", |op| {
        paths_under(
            op,
            Coverage::Graphics(4),
            "the 250 paths at a 4-bit graphics level",
        );
    });
    group.operation("100 paths at 300 dpi", |op| {
        let many_page = paths_page(100);
        op.per(renders(&many_page, 300.0, 1));
        op.iter(move || black_box(many_page.render(&RenderOptions::at_dpi(300.0))));
    });
    // The 250 paths' curves: two in five of them.
    group.operation("the 100 stroked curves alone at 150 dpi", |op| {
        let curves_page = Document::open(stored("curves-100.pdf", || inputs::curves(100)))
            .expect("the curves open")
            .page(0)
            .expect("a page");
        op.per(renders(&curves_page, 150.0, 1));
        op.iter(move || black_box(curves_page.render(&RenderOptions::at_dpi(150.0))));
    });

    // ---- shadings, the committed fixtures and tiling ----------------------

    group.operation("an axial shading over a half-size page at 300 dpi", |op| {
        op.per(renders(&shaded_half, 300.0, 1));
        op.iter(|| black_box(shaded_half.render(&RenderOptions::at_dpi(300.0))));
    });

    group.operation("the mesh shadings fixture at 150 dpi", |op| {
        op.per(renders(&mesh_page, 150.0, 7));
        op.iter(|| {
            for _ in 0..7 {
                black_box(mesh_page.render(&RenderOptions::at_dpi(150.0)));
            }
        });
    });
    group.operation("the mesh shadings fixture at 300 dpi", |op| {
        op.per(renders(&mesh_page, 300.0, 3));
        op.iter(|| {
            for _ in 0..3 {
                black_box(mesh_page.render(&RenderOptions::at_dpi(300.0)));
            }
        });
    });

    group.operation("the transparency fixture at 150 dpi", |op| {
        let glass_page = fixture("transparency.pdf").page(0).expect("a page");
        op.per(renders(&glass_page, 150.0, 9));
        op.iter(move || {
            for _ in 0..9 {
                black_box(glass_page.render(&RenderOptions::at_dpi(150.0)));
            }
        });
    });
    // RC-07.16a: the same nine renders at sixteen bits a component, its groups
    // and soft masks composited at that depth; at eight in the planning
    // baseline.
    group.operation("the transparency fixture at 150 dpi at 16 bits", |op| {
        let glass_page = fixture("transparency.pdf").page(0).expect("a page");
        let options = sixteen_bits(150.0);
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            glass_page.render(&options).format.is_wide(),
            "the transparency fixture comes back at sixteen bits"
        );
        op.per(renders(&glass_page, 150.0, 9));
        op.iter(move || {
            for _ in 0..9 {
                black_box(glass_page.render(&options));
            }
        });
    });

    // The fifty strips cover exactly what the one rectangle covers, so the
    // two pages paint the same area through the same pattern.
    group.operation("a page tiled by one pattern fill at 150 dpi", |op| {
        let once_page = Document::open(stored("tiling-1.pdf", || inputs::tiling(1)))
            .expect("the tiled page opens")
            .page(0)
            .expect("a page");
        op.per(renders(&once_page, 150.0, 1));
        op.iter(move || black_box(once_page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation("a page tiled by 50 pattern fills at 150 dpi", |op| {
        let fifty_page = Document::open(stored("tiling-50.pdf", || inputs::tiling(50)))
            .expect("the tiled page opens")
            .page(0)
            .expect("a page");
        op.per(renders(&fifty_page, 150.0, 1));
        op.iter(move || black_box(fifty_page.render(&RenderOptions::at_dpi(150.0))));
    });

    // ---- threads ----------------------------------------------------------

    // Ruling 5: the four bands, put back together, are the page.
    group.operation("the 300-dpi text page in 4 bands on 4 threads", |op| {
        let text_page: &Page = &text_page;
        let whole = text_page.render(&RenderOptions::at_dpi(300.0));
        let (width, height) = (whole.width, whole.height);
        let source = band_source(text_page);
        assert!(
            in_bands(&source, 300.0, width, height) == whole.data,
            "the four bands are the whole page byte for byte"
        );
        op.per(renders(text_page, 300.0, 1));
        op.iter(move || black_box(in_bands(&source, 300.0, width, height)));
    });

    // RC-16.6a: the same page in bands of 256 rows into a PNG sink, held
    // before it is timed to write the page's own PNG byte for byte; the
    // planning baseline's arm renders the page whole and writes its PNG.
    group.operation("the 300-dpi text page in 256-row bands to PNG", |op| {
        let text_page: &Page = &text_page;
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            banded_png(text_page) == text_page.render(&RenderOptions::at_dpi(300.0)).to_png(),
            "the page in bands writes the page's PNG byte for byte"
        );
        op.per(renders(text_page, 300.0, 1));
        op.iter(|| black_box(banded_png(text_page)));
    });

    group.operation("8 half-size text pages at 150 dpi on 1 thread", |op| {
        op.per(Per::Pages(8));
        op.iter(|| black_box(every_page_on(&eight, 150.0, 1)));
    });
    group.operation("8 half-size text pages at 150 dpi on 4 threads", |op| {
        op.per(Per::Pages(8));
        op.iter(|| black_box(every_page_on(&eight, 150.0, 4)));
    });

    // ---- an annotation changed --------------------------------------------

    // The square's appearance replaced and appended through the facade's
    // edit-and-reopen door (`change`), which hands back the document reopened
    // over the update and patches a page of it.
    let form = LazyCell::new(|| inputs::first_appearance(&annotated));
    let changed = |grey: f64| change(&annotated, *form, grey);
    let annotated_page = LazyCell::new(|| {
        let annotated_page = annotated.page(0).expect("a page");
        let before = annotated_page.render(&RenderOptions::at_dpi(150.0));
        let after = changed_document(&changed(0.2))
            .page(0)
            .expect("a page")
            .render(&RenderOptions::at_dpi(150.0));
        assert!(before.data != after.data, "the changed appearance draws");
        annotated_page
    });
    group.operation("the annotated text page at 150 dpi", |op| {
        op.per(renders(&annotated_page, 150.0, 2));
        op.iter(|| {
            for _ in 0..2 {
                black_box(annotated_page.render(&RenderOptions::at_dpi(150.0)));
            }
        });
    });
    // Each change is appended and reopened untimed, beside a copy of the
    // bitmap `the annotated text page at 150 dpi` renders, and what is timed
    // is the patch of that bitmap (`redraw`): the 100 x 100 pt square's
    // rectangle rendered and written over it, one change an iteration.
    // Untimed first: the patch takes the page, and is the page drawn whole
    // after the change.
    group.operation("re-render a changed 100x100 pt annotation", |op| {
        let options = RenderOptions::at_dpi(150.0);
        let before = annotated_page.render(&options);
        let appended = changed(0.5);
        #[cfg(not(tinker_planning_baseline))]
        assert_eq!(
            appended
                .patch(0, &mut before.clone(), &options)
                .expect("the changed page")
                .fallback,
            None,
            "the page is patched, not drawn whole"
        );
        let mut patched = before.clone();
        let redrawn = redraw(&appended, &mut patched, &options).unwrap_or(patched);
        let full = changed_document(&appended)
            .page(0)
            .expect("a page")
            .render(&options);
        assert!(
            redrawn.data == full.data && redrawn.warnings == full.warnings,
            "the patch is the full render after the change"
        );
        op.per(renders(&annotated_page, 150.0, 1));
        let changed = &changed;
        op.iter_batched(
            move || (changed(0.5), before.clone()),
            move |(changed, mut bitmap)| {
                let drawn = redraw(&changed, &mut bitmap, &options);
                black_box((bitmap, drawn))
            },
            BatchSize::PerIteration,
        );
    });

    // ---- the image pages ----------------------------------------------------

    // The display list is recorded once and its renders share the decoded
    // image, so what is timed is the replay.
    group.operation(
        "replay the half-size Flate RGB image page at 150 dpi",
        |op| {
            let flate_half = image_page(
                stored("flate-half.pdf", || inputs::flate_page(2)),
                SampleCodec::Stream,
            );
            let replayed = flate_half.display_list();
            op.per(renders(&flate_half, 150.0, 1));
            op.iter(move || black_box(replayed.render(&RenderOptions::at_dpi(150.0))));
        },
    );
    // Drawn at the image's own resolution, so each sample is converted once:
    // the unit is the image's samples.
    group.calibrated(
        "a quarter-size ICC-based CMYK image to sRGB at 300 dpi",
        |op| {
            let cmyk_page = image_page(
                stored("cmyk-quarter.pdf", || inputs::cmyk_page(4)),
                SampleCodec::Stream,
            );
            let (width, height) = inputs::scan_part(4);
            op.per(Per::Pixels(u64::from(width) * u64::from(height)));
            op.iter(move || black_box(cmyk_page.render(&RenderOptions::at_dpi(300.0))));
        },
    );
    // The CMYK page's samples as RGB under `/ICCBased` over a version 5
    // profile of multi-process elements (`inputs::v5_page`), drawn at the
    // image's own resolution so each sample is converted once through the
    // pipeline's grid: the unit is the image's samples. The planning
    // baseline reads no version 5 profile, so its arm draws the CMYK page,
    // its own ICC image of as many samples, in this one's place.
    group.operation(
        "an ICC-based image to sRGB through a v5 multi-process profile",
        |op| {
            let v5_page = v5_image_page();
            let (width, height) = inputs::scan_part(4);
            op.per(Per::Pixels(u64::from(width) * u64::from(height)));
            op.iter(move || black_box(v5_page.render(&RenderOptions::at_dpi(300.0))));
        },
    );
    // RC-01's page at A4 (`inputs::intents_page`): under each of Table 69's
    // intents a fill, an image and an axial shading in one ICC space, so each
    // intent's transform is compiled, the image decoded once in each and each
    // shading's pixels converted through its own. The planning baseline,
    // which reads no intent, draws the same page.
    group.operation(
        "render an ICC page under each rendering intent at 150 dpi",
        |op| {
            let intents = Document::open(stored("icc-intents.pdf", inputs::intents_page))
                .expect("the intents page opens")
                .page(0)
                .expect("a page");
            four_intents(&intents);
            op.per(renders(&intents, 150.0, 1));
            op.iter(move || black_box(intents.render(&RenderOptions::at_dpi(150.0))));
        },
    );

    // ---- separations ------------------------------------------------------

    // RC-04.16's fixture (`inputs::separations_page`): four spots on their
    // plates through fills, text, two groups, an image and a stencil, a
    // shading and a mesh, the page `separations.rs` fingerprints; its eight
    // plates a call. The unit is the page's pixels at 150 dpi. The planning
    // baseline has no separations, so its arm draws the page as its process
    // inks in their place.
    group.operation("the separations fixture's plates at 150 dpi", |op| {
        let fixture = Document::open(stored("separations.pdf", inputs::separations_page))
            .expect("the separations fixture opens")
            .page(0)
            .expect("a page");
        #[cfg(not(tinker_planning_baseline))]
        holds_its_plates(&fixture, 150.0, 8, "the separations fixture");
        op.per(renders(&fixture, 150.0, 1));
        op.iter(move || black_box(plates_at(&fixture, 150.0)));
    });
    // RC-04.15's page (`inputs::spots_page(64)`): A4 whose sixteen `/DeviceN`
    // spaces name sixty-four spots, each filling a square of its own, so its
    // sixty-eight plates, the cap's, a call at 72 dpi; the planning
    // baseline's arm draws its process inks in their place.
    group.operation("the 64-spot page's 68 plates at 72 dpi", |op| {
        let spots = Document::open(stored("spots-64.pdf", || inputs::spots_page(64)))
            .expect("the 64-spot page opens")
            .page(0)
            .expect("a page");
        #[cfg(not(tinker_planning_baseline))]
        holds_its_plates(&spots, 72.0, 68, "the 64-spot page");
        op.per(renders(&spots, 72.0, 1));
        op.iter(move || black_box(plates_at(&spots, 72.0)));
    });
    // RC-03's overprint page (`inputs::overprint_page`), the page
    // `determinism.rs` fingerprints: a fill, a glyph, an image, a shading and
    // a group overprinting process and spot inks, drawn with overprint
    // simulated. The planning baseline simulates none, so its arm draws the
    // page plain.
    group.operation(
        "render an overprinted CMYK-plus-spot page at 150 dpi",
        |op| {
            let page = Document::open(stored("overprint.pdf", inputs::overprint_page))
                .expect("the overprint page opens")
                .page(0)
                .expect("a page");
            let options = overprinting(150.0);
            #[cfg(not(tinker_planning_baseline))]
            assert!(
                page.render(&options).data != page.render(&RenderOptions::at_dpi(150.0)).data,
                "simulating overprint changes the overprint page"
            );
            op.per(renders(&page, 150.0, 1));
            op.iter(move || black_box(page.render(&options)));
        },
    );
    // RC-05.6a: a page of mixed fills and an image, unproofed and proofed
    // through a LUT CMYK profile. The planning baseline proofs nothing, so
    // its arm draws the page plain.
    group.operation("a page of mixed fills and an image at 150 dpi", |op| {
        let page = Document::open(stored("proof.pdf", inputs::proof_page))
            .expect("the proof page opens")
            .page(0)
            .expect("a page");
        op.per(renders(&page, 150.0, 1));
        op.iter(move || black_box(page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation(
        "the mixed page proofed through a LUT CMYK profile at 150 dpi",
        |op| {
            let page = Document::open(stored("proof.pdf", inputs::proof_page))
                .expect("the proof page opens")
                .page(0)
                .expect("a page");
            let options = proofing(150.0);
            #[cfg(not(tinker_planning_baseline))]
            assert!(
                page.render(&options).data != page.render(&RenderOptions::at_dpi(150.0)).data,
                "the proof changes the page"
            );
            op.per(renders(&page, 150.0, 1));
            op.iter(move || black_box(page.render(&options)));
        },
    );
    // RC-06.7a: the output models on a text-and-image page — `Bgra8` and a
    // LUT CMYK destination at 150 dpi, one bit by each screening at 300 dpi
    // — each beside the page's `Rgba8` render at that resolution. The
    // planning baseline has none of them, so its arms draw the page plain.
    let text_image = LazyCell::new(|| {
        Document::open(stored("text-image.pdf", inputs::text_image_page))
            .expect("the text-and-image page opens")
    });
    group.operation("the text-and-image page at 150 dpi", |op| {
        let page = text_image.page(0).expect("a page");
        op.per(renders(&page, 150.0, 1));
        op.iter(move || black_box(page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation("the text-and-image page as Bgra8 at 150 dpi", |op| {
        let page = text_image.page(0).expect("a page");
        let options = blue_first(150.0);
        #[cfg(not(tinker_planning_baseline))]
        assert_eq!(
            page.render(&options).format,
            tinker_pdf::PixelFormat::Bgra8,
            "the page comes back blue first"
        );
        op.per(renders(&page, 150.0, 1));
        op.iter(move || black_box(page.render(&options)));
    });
    group.operation(
        "the text-and-image page to a LUT CMYK destination at 150 dpi",
        |op| {
            let page = text_image.page(0).expect("a page");
            let options = to_destination(150.0);
            #[cfg(not(tinker_planning_baseline))]
            assert_eq!(
                page.render(&options).format,
                tinker_pdf::PixelFormat::CmykA8,
                "the page comes back as the destination's inks"
            );
            op.per(renders(&page, 150.0, 1));
            op.iter(move || black_box(page.render(&options)));
        },
    );
    group.operation("the text-and-image page at 300 dpi", |op| {
        let page = text_image.page(0).expect("a page");
        op.per(renders(&page, 300.0, 1));
        op.iter(move || black_box(page.render(&RenderOptions::at_dpi(300.0))));
    });
    group.operation(
        "the text-and-image page to 1 bit by ordered dither at 300 dpi",
        |op| screened_row(op, text_image.page(0).expect("a page"), true),
    );
    group.operation(
        "the text-and-image page to 1 bit by error diffusion at 300 dpi",
        |op| screened_row(op, text_image.page(0).expect("a page"), false),
    );
    // RC-08.12a: the device-state page under each key the renderer applies
    // that costs most, beside the same page without it — a type 1 halftone
    // screening the 1-bit output, and four transfer functions over every
    // fill, image and shading. The planning baseline screens by no halftone
    // and applies no transfer function, so its arms draw the page plain.
    let device_state = |name: &str, state: &'static str| {
        Document::open(stored(name, move || inputs::device_state_page(state)))
            .expect("the device-state page opens")
    };
    group.operation("the device-state page to 1 bit at 150 dpi", |op| {
        let document = device_state("device-state.pdf", "");
        halftoned_row(op, document.page(0).expect("a page"));
    });
    group.operation(
        "the device-state page under a type 1 halftone, 1 bit, 150 dpi",
        |op| {
            let document = device_state("device-state-halftone.pdf", inputs::TYPE_1_HALFTONE);
            halftoned_row(op, document.page(0).expect("a page"));
        },
    );
    group.operation("the device-state page at 150 dpi", |op| {
        let page = device_state("device-state.pdf", "")
            .page(0)
            .expect("a page");
        op.per(renders(&page, 150.0, 1));
        op.iter(move || black_box(page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation(
        "the device-state page under four transfer functions at 150 dpi",
        |op| {
            let page = device_state("device-state-transfers.pdf", inputs::FOUR_TRANSFERS)
                .page(0)
                .expect("a page");
            #[cfg(not(tinker_planning_baseline))]
            {
                let plain = device_state("device-state.pdf", "")
                    .page(0)
                    .expect("a page");
                assert_ne!(
                    page.render(&RenderOptions::at_dpi(150.0)).data,
                    plain.render(&RenderOptions::at_dpi(150.0)).data,
                    "the transfer functions move the page"
                );
            }
            op.per(renders(&page, 150.0, 1));
            op.iter(move || black_box(page.render(&RenderOptions::at_dpi(150.0))));
        },
    );
    group.operation("the half-size JPEG page at 72 dpi", |op| {
        let jpeg_half = image_page(
            stored("jpeg-half.pdf", || inputs::jpeg_page_part(2)),
            SampleCodec::Dct,
        );
        op.per(renders(&jpeg_half, 72.0, 1));
        op.iter(move || black_box(jpeg_half.render(&RenderOptions::at_dpi(72.0))));
    });
    group.operation("the quarter-size JPEG page at 300 dpi", |op| {
        op.per(renders(&jpeg_quarter, 300.0, 1));
        op.iter(|| black_box(jpeg_quarter.render(&RenderOptions::at_dpi(300.0))));
    });
    // The page opened afresh under the budget the operation states and drawn
    // once at 150 dpi, untimed, so the timed render at 300 dpi is the second
    // the page sees and is served by the document's cache: at both
    // resolutions the JPEG is drawn larger than half its samples, so both
    // draws ask its full-size decode, which the first keeps
    // (`docs/design/performance.md`, P-16, "What a second render at another
    // dpi reuses"). The planning baseline has no cache, and its arm draws the
    // page a second time decoding everything again.
    group.operation(
        "the quarter-size JPEG page at 300 dpi, second render in 64 MiB",
        |op| {
            op.per(renders(&jpeg_quarter, 300.0, 1));
            #[cfg(not(tinker_planning_baseline))]
            served_by_the_cache(&jpeg_quarter_bytes);
            op.iter_batched(
                || {
                    let page = under_the_budget(jpeg_quarter_bytes.clone())
                        .page(0)
                        .expect("a page");
                    black_box(page.render(&RenderOptions::at_dpi(150.0)));
                    page
                },
                |page| black_box(page.render(&RenderOptions::at_dpi(300.0))),
                BatchSize::PerIteration,
            );
        },
    );
    // RC-12.7a: the quarter-size JPEG page laid out at 300 dpi, its image the
    // placeholder and never decoded, beside its whole render, which the
    // planning baseline's arm draws in its place, eight renders an iteration.
    group.operation("the quarter-size JPEG page at 300 dpi, layout only", |op| {
        let jpeg_quarter: &Page = &jpeg_quarter;
        let options = laid_out_at_300();
        #[cfg(not(tinker_planning_baseline))]
        {
            let laid = jpeg_quarter.render(&options);
            assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
            let n = laid.components();
            let middle = (laid.height / 2) as usize * laid.stride + (laid.width / 2) as usize * n;
            assert_eq!(
                &laid.data[middle..middle + 3],
                &[0xBF; 3],
                "the image is its placeholder"
            );
        }
        op.per(renders(jpeg_quarter, 300.0, 8));
        op.iter(move || {
            for _ in 0..8 {
                black_box(jpeg_quarter.render(&options));
            }
        });
    });
    group.operation("the quarter-size JPEG 2000 page at 72 dpi", |op| {
        let jpx_page = image_page(
            stored("jpx-quarter.pdf", inputs::jpx_page_part),
            SampleCodec::Jpx,
        );
        op.per(renders(&jpx_page, 72.0, 1));
        op.iter(move || black_box(jpx_page.render(&RenderOptions::at_dpi(72.0))));
    });
    group.operation("the half-size G4 scan page at 150 dpi", |op| {
        let g4_page = image_page(
            stored("g4-half.pdf", || inputs::g4_page(2)),
            SampleCodec::CcittFax,
        );
        op.per(renders(&g4_page, 150.0, 1));
        op.iter(move || black_box(g4_page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation("the half-size JBIG2 scan page at 150 dpi", |op| {
        let jbig2_page = image_page(
            stored("jbig2-half.pdf", || inputs::jbig2_page(2)),
            SampleCodec::Jbig2,
        );
        op.per(renders(&jbig2_page, 150.0, 1));
        op.iter(move || black_box(jbig2_page.render(&RenderOptions::at_dpi(150.0))));
    });
    group.operation("the quarter-size Flate RGB image page at 72 dpi", |op| {
        let flate_quarter = image_page(
            stored("flate-quarter.pdf", || inputs::flate_page(4)),
            SampleCodec::Stream,
        );
        op.per(renders(&flate_quarter, 72.0, 1));
        op.iter(move || black_box(flate_quarter.render(&RenderOptions::at_dpi(72.0))));
    });

    // The write group's page of colour glyphs (FT-06.17a): 25 lines of 21
    // capitals of `inputs::colour_face()`, each a Type 3 glyph whose
    // procedure fills its disc with a radial gradient, its eyes with a solid
    // and its mouth with a linear gradient, every glyph drawn where it stands.
    // The planning baseline, which has no colour glyphs, draws the same lines
    // in the face's outlines in its place.
    group.operation("render a page of colour glyphs at 150 dpi", |op| {
        let colour_page = colour_glyphs_page();
        op.per(renders(&colour_page, 150.0, 1));
        op.iter(move || black_box(colour_page.render(&RenderOptions::at_dpi(150.0))));
    });

    // ---- through the CLI: the PNGs `tpdf render` writes ------------------

    group.operation("the half-size text page to PNG at 150 dpi, CLI", |op| {
        let (width, height) = rendered_size(&half_text, 150.0);
        let half_pdf: &Path = &half_pdf;
        let at_150 = Cli::new("render-text-150");
        let out_150 = at_150.out("png");
        let (ran, written) = (at_150.clone(), out_150.clone());
        op.per(Per::Pixels(u64::from(width) * u64::from(height)));
        op.iter(move || at_150.run(&[&"render", &half_pdf, &"--out", &out_150, &"--dpi", &"150"]));
        op.after(move || {
            assert_eq!(
                ran.pngs(&written),
                [("dense-half-1-0001.png".to_string(), width, height)],
                "one PNG, the page at 150 dpi"
            );
        });
    });
    group.operation("the quarter-size text page to PNG at 300 dpi, CLI", |op| {
        let (width, height) = rendered_size(&quarter_text, 300.0);
        let quarter_pdf: &Path = &quarter_pdf;
        let at_300 = Cli::new("render-text-300");
        let out_300 = at_300.out("png");
        let (ran, written) = (at_300.clone(), out_300.clone());
        op.per(Per::Pixels(u64::from(width) * u64::from(height)));
        op.iter(move || {
            at_300.run(&[
                &"render",
                &quarter_pdf,
                &"--out",
                &out_300,
                &"--dpi",
                &"300",
            ])
        });
        op.after(move || {
            assert_eq!(
                ran.pngs(&written),
                [("dense-quarter-1-0001.png".to_string(), width, height)],
                "one PNG, the page at 300 dpi"
            );
        });
    });
    group.operation("8 quarter-size pages to PNG at 150 dpi, 1 job, CLI", |op| {
        let quarter_eight: &[u8] = &quarter_eight;
        let eight_pdf: &Path = &eight_pdf;
        let serial = Cli::new("render-8-jobs-1");
        let out_serial = serial.out("png");
        let (ran, written) = (serial.clone(), out_serial.clone());
        op.per(Per::Pages(8));
        op.iter(move || {
            serial.run(&[
                &"render",
                &eight_pdf,
                &"--out",
                &out_serial,
                &"--dpi",
                &"150",
                &"--jobs",
                &"1",
            ])
        });
        op.after(move || assert_eight_pngs(&ran, &written, quarter_eight));
    });
    group.operation(
        "8 quarter-size pages to PNG at 150 dpi, 4 jobs, CLI",
        |op| {
            let quarter_eight: &[u8] = &quarter_eight;
            let eight_pdf: &Path = &eight_pdf;
            let parallel = Cli::new("render-8-jobs-4");
            let out_parallel = parallel.out("png");
            let (ran, written) = (parallel.clone(), out_parallel.clone());
            op.per(Per::Pages(8));
            op.iter(move || {
                parallel.run(&[
                    &"render",
                    &eight_pdf,
                    &"--out",
                    &out_parallel,
                    &"--dpi",
                    &"150",
                    &"--jobs",
                    &"4",
                ])
            });
            op.after(move || assert_eight_pngs(&ran, &written, quarter_eight));
        },
    );

    // ---- the substituted text page, metric matching off and on -----------

    // FT-14.5a: `inputs::producer(1)`, the text page's text in unembedded
    // standard-14 Helvetica, drawn through Liberation Sans with the
    // document's metric matching off and on; on, each glyph is fitted to the
    // width Helvetica's metrics state and drawn unhinted. Two calls an
    // iteration, as the text page at 150 dpi makes, whose page draws the same
    // text through a face it embeds.
    group.operation(
        "the substituted text page at 150 dpi, metric matching off",
        |op| {
            let page = substituted_page(&substituted_bytes, false);
            op.per(renders(&page, 150.0, 2));
            op.iter(move || {
                for _ in 0..2 {
                    black_box(page.render(&RenderOptions::at_dpi(150.0)));
                }
            });
        },
    );
    group.operation(
        "the substituted text page at 150 dpi, metric matching on",
        |op| {
            let page = substituted_page(&substituted_bytes, true);
            op.per(renders(&page, 150.0, 2));
            op.iter(move || {
                for _ in 0..2 {
                    black_box(page.render(&RenderOptions::at_dpi(150.0)));
                }
            });
        },
    );

    // FT-14.7: `inputs::bold_italic_page`, the text page's text in an
    // unembedded bold italic a host draws in its one face, Liberation Sans
    // Regular, with the document's metric matching on: each glyph
    // emboldened, scaled to its font's heights, fitted to its width and
    // sheared.
    group.operation(
        "the substituted bold italic page at 150 dpi, metric matching on",
        |op| {
            let page = substituted_page(&bold_italic_bytes, true);
            op.per(renders(&page, 150.0, 2));
            op.iter(move || {
                for _ in 0..2 {
                    black_box(page.render(&RenderOptions::at_dpi(150.0)));
                }
            });
        },
    );

    // ---- a page of unembedded CJK text through the bundled face ----------

    // FT-01.11: `inputs::cjk_page`, its Adobe-Japan1 text drawn through
    // Source Han Sans JP, which a process makes ready — the face's WOFF2 file
    // unpacked and the collection's CMaps inverted — on its first request.
    // The first render is a `tpdf` child a call, so every call is a process's
    // first; the child must carry the face, and one that does not reports the
    // font, which the check after the runs refuses.
    #[cfg(feature = "cjk-fonts")]
    group.operation(
        "the CJK page at 150 dpi, bundled face, first render, CLI",
        |op| {
            let (width, height) = rendered_size(&cjk_bytes, 150.0);
            let cjk_pdf: &Path = &cjk_pdf;
            let first = Cli::new("render-cjk-first");
            let out = first.out("png");
            let (ran, written) = (first.clone(), out.clone());
            op.per(Per::Pixels(u64::from(width) * u64::from(height)));
            op.iter(move || first.run(&[&"render", &cjk_pdf, &"--out", &out, &"--dpi", &"150"]));
            op.after(move || {
                assert_eq!(
                    ran.pngs(&written),
                    [("cjk-0001.png".to_string(), width, height)],
                    "one PNG, the page at 150 dpi"
                );
                let said = ran.stdout();
                assert!(
                    !said.lines().any(|line| line.starts_with("  ")),
                    "the child drew the page through the bundled face and reported nothing; \
                     a child built without `cjk-fonts` reports the font: {said}"
                );
            });
        },
    );
    // The second: the page opened once and drawn once, untimed, so the face
    // is ready and the collection inverted before the first timed render.
    #[cfg(feature = "cjk-fonts")]
    group.operation(
        "the CJK page at 150 dpi, bundled face, second render",
        |op| {
            let cjk = Document::open(cjk_bytes.clone())
                .expect("the CJK page opens")
                .page(0)
                .expect("a page");
            drawn_through_the_bundled_face(&cjk);
            op.per(renders(&cjk, 150.0, 1));
            op.iter(move || black_box(cjk.render(&RenderOptions::at_dpi(150.0))));
        },
    );

    group.finish();
}

/// The eight pages' render wrote a PNG a page, in order, each the page at
/// 150 dpi.
fn assert_eight_pngs(cli: &Cli, out: &std::path::Path, bytes: &[u8]) {
    let size = rendered_size(bytes, 150.0);
    let pngs = cli.pngs(out);
    assert_eq!(pngs.len(), 8, "a PNG a page");
    for (at, (name, width, height)) in pngs.iter().enumerate() {
        assert_eq!(name, &format!("dense-quarter-8-{:04}.png", at + 1));
        assert_eq!((*width, *height), size, "{name} is the page at 150 dpi");
    }
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = render
}
criterion_main!(benches);
