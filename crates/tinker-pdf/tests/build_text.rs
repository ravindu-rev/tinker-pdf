//! Pages from annotated content text (`docs/features/creation.md`, *Pages from
//! text*): each text of `testdata/content-text/` beside the document the
//! builder's own calls make of the same pages, which has to draw and to read
//! as it does.
//!
//! What each directive says of a page, and every slip a text can have, is
//! `crates/tinker-pdf-cos/tests/build_text.rs`'s.

mod render_support;
mod written_support;

use std::path::PathBuf;
use std::sync::Arc;

use render_support::{fallback_face, ink, same_picture};
use tinker_pdf::{
    ContentTextError, ContentTextProblem, Document, DocumentBuilder, Fill, Glyph, ImageData,
    LineCap, LineJoin, PageBuilder, Path, PathStyle, RenderOptions, SimpleFontProvider, Stroke,
};
use tinker_pdf_cos::build::{CompressedImage, ImageColorSpace, ImageFilter};
use tinker_pdf_cos::{bmp_image, gif_image, jxr_image, png_image, tiff_image, webp_image};
use tinker_pdf_filters::Limits;

/// A file by the name a text has for it, which is relative to the text.
fn file(name: &str) -> Result<Vec<u8>, String> {
    let texts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/content-text");
    std::fs::read(texts.join(name)).map_err(|error| format!("{name}: {error}"))
}

/// The same, which has to be there.
fn held(name: &str) -> Vec<u8> {
    file(name).unwrap_or_else(|error| panic!("{error}"))
}

/// The font crate's Latin, Greek and Cyrillic faces.
fn liberation(name: &str) -> Vec<u8> {
    held(&format!(
        "../../crates/tinker-pdf-font/data/liberation/{name}.ttf"
    ))
}

/// `shapes.txt`, drawn.
fn shapes() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    let filled = |color| PathStyle::filled(Fill::of_color(color));
    builder.add_page(200.0, 160.0, |page| {
        page.set_fill_rgb(0.2, 0.4, 0.8);
        let shape = Path::new().rectangle(20.0, 20.0, 60.0, 40.0);
        assert!(page.draw(&shape, &PathStyle::filled(Fill::default())));
        let dashed = Stroke {
            color: Some([0.8, 0.1, 0.1]),
            cap: LineCap::Round,
            join: LineJoin::Round,
            dashes: vec![9.0, 6.0],
            dash_phase: 2.0,
            ..Stroke::of_width(3.0)
        };
        let roof = Path::new().polyline(&[[100.0, 30.0], [140.0, 70.0], [180.0, 30.0]]);
        assert!(page.draw(&roof, &PathStyle::stroked(dashed)));
        let arch = Path::new()
            .move_to([120.0, 100.0])
            .curve_to([120.0, 130.0], [170.0, 130.0], [170.0, 100.0])
            .close();
        let both = PathStyle {
            stroke: Some(Stroke::of_width(1.0)),
            fill: Some(Fill::default()),
        };
        assert!(page.draw(&arch, &both));
        // What the text clips the two to, worked out.
        let green = Path::new().rectangle(20.0, 80.0, 30.0, 30.0);
        assert!(page.draw(&green, &filled([0.0, 0.6, 0.3])));
        let yellow = Path::new().rectangle(40.0, 100.0, 40.0, 40.0);
        assert!(page.draw(&yellow, &filled([0.9, 0.8, 0.1])));
    });

    let mut turned = builder.begin_page(200.0, 160.0);
    assert!(turned.set_rotation(90));
    turned.fill_rect(10.0, 10.0, 180.0, 20.0, 0.5);
    let red = Stroke {
        color: Some([1.0, 0.0, 0.0]),
        ..Stroke::of_width(6.0)
    };
    let slope = Path::new().line([20.0, 60.0], [180.0, 140.0]);
    assert!(turned.draw(&slope, &PathStyle::stroked(red)));
    let blue = Stroke {
        color: Some([0.0, 0.0, 1.0]),
        join: LineJoin::Bevel,
        ..Stroke::of_width(4.0)
    };
    let frame = Path::new().rectangle(60.0, 50.0, 50.0, 30.0);
    assert!(turned.draw(&frame, &PathStyle::stroked(blue)));
    builder.push_page(turned);

    let samples = [200, 20, 20, 20, 200, 40, 40, 50, 220, 240, 200, 20];
    let small = ImageData::Rgb8 {
        width: 2,
        height: 2,
        data: &samples,
    };
    assert!(builder.add_image(b"Small", &small));
    let mut moved = builder.begin_page(120.0, 100.0);
    assert!(moved.set_media_box(-50.0, -40.0, 70.0, 60.0));
    let holed = Path::new()
        .rectangle(-40.0, -30.0, 80.0, 60.0)
        .rectangle(0.0, -10.0, 20.0, 20.0);
    let odd = PathStyle::filled(Fill {
        color: Some([0.1, 0.6, 0.6]),
        even_odd: true,
    });
    assert!(moved.draw(&holed, &odd));
    moved.image(b"Small", 20.0, 10.0, 32.0, 32.0);
    builder.push_page(moved);

    let mut empty = builder.begin_page(120.0, 100.0);
    assert!(empty.set_media_box(-50.0, -40.0, 70.0, 60.0));
    builder.push_page(empty);
    builder
}

/// `fonts.txt`, drawn.
fn fonts() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    let serif = liberation("LiberationSerif-Regular");
    assert!(builder.add_embedded_font(b"Serif", b"LiberationSerif", &serif));
    let slant = liberation("LiberationSans-BoldItalic");
    assert!(builder.add_embedded_font(b"Slant", b"LiberationSans-BoldItalic", &slant));
    let mono = liberation("LiberationMono-Regular");
    assert!(builder.add_cid_font(b"Mono", b"LiberationMono", &mono));
    // The face the text's web font packs.
    let boxes = held("../../crates/tinker-pdf-font/tests/woff/synthetic-2.ttf");
    assert!(builder.add_cid_font(b"Boxes", b"TinkerSynthetic2", &boxes));
    assert!(builder.add_base_font(b"Own", b"Helvetica"));
    let italic = liberation("LiberationSerif-Italic");
    assert!(builder.add_embedded_font(b"Italic", b"LiberationSerif-Italic", &italic));

    let glyphs = |page: &mut PageBuilder, font: &[u8], size, y, glyphs: &[u16], text| {
        let glyphs: Vec<_> = glyphs.iter().map(|&id| Glyph { id, text: "" }).collect();
        assert!(page.begin_stated(text));
        assert!(page.glyphs(font, size, 20.0, y, &glyphs));
        assert!(page.end_stated());
    };
    builder.add_page(300.0, 200.0, |page| {
        let (codes, says) = (b"Serifs (and a caf\xE9)", "Serifs (and a caf\u{E9})");
        page.encoded_text(b"Serif", 24.0, 20.0, 160.0, (0.0, 0.0), codes, says);
        page.text(b"Slant", 18.0, 20.0, 130.0, "leaning over");
        page.text(b"Own", 18.0, 20.0, 100.0, "AAA");
        glyphs(page, b"Mono", 18.0, 70.0, &[55, 72, 86, 87], "Test");
        glyphs(page, b"Boxes", 40.0, 30.0, &[33, 34, 256], "boxes");
    });
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"Italic", 30.0, 20.0, 100.0, "another face");
        page.set_fill_rgb(1.0, 0.0, 0.0);
        page.text(b"Serif", 30.0, 20.0, 50.0, "and an old one");
    });
    builder
}

/// `cjk.txt`, set.
#[cfg(feature = "cmap-predefined")]
fn cjk() -> DocumentBuilder {
    use tinker_pdf::typeset::{SetText, TextFont, TextStyle};
    use tinker_pdf::{CharacterCollection, CjkFont};

    let font = |name: &str, ordering: &str, supplement| {
        let collection = CharacterCollection {
            registry: "Adobe".to_owned(),
            ordering: ordering.to_owned(),
            supplement: Some(supplement),
        };
        CjkFont::new(name, &collection).expect("a collection there is")
    };
    let words = "\u{65E5}\u{672C}";
    let set = [
        (
            font("STSong-Light", "GB1", 5).with_serifs(),
            20.0,
            150.0,
            words,
        ),
        (
            font("MSung-Light", "CNS1", 6).with_serifs(),
            120.0,
            150.0,
            words,
        ),
        (
            font("KozMinPr6N-Regular", "Japan1", 6).with_serifs(),
            20.0,
            50.0,
            "\u{65E5}\u{672C}\u{8A9E}",
        ),
        (font("HYGothic-Medium", "Korea1", 2), 140.0, 50.0, words),
    ];
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(240.0, 200.0);
    for (font, x, y, text) in set {
        let style = TextStyle::new(&TextFont::cjk(font), 40.0);
        let line = builder.set_text(&mut page, &style, x, y, text);
        assert!(line.is_some(), "{text}");
    }
    builder.push_page(page);
    builder
}

/// `images.txt`, drawn.
fn images() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    let limits = Limits::new(1 << 24);
    let images = |name: &str| held(&format!("../../crates/tinker-pdf-filters/tests/{name}"));
    let pages = |name: &str| held(&format!("../../crates/tinker-pdf/tests/cbz/source/{name}"));

    let png = png_image(&pages("page1.png"), &limits).expect("a PNG");
    assert!(builder.add_image(b"Png", &png.image()));
    let jpeg = pages("page3.jpg");
    assert!(builder.add_image(b"Jpeg", &ImageData::Jpeg(&jpeg)));
    let gif = images("images/gif/pillow-interlaced-40x24.gif");
    let gif = gif_image(&gif, &limits).expect("a GIF");
    assert!(builder.add_image(b"Gif", &gif.image()));
    let webp = images("images/webp/pillow-lossless-rgba-m6-96x64.webp");
    let webp = webp_image(&webp, &limits).expect("a WebP");
    assert!(builder.add_image(b"Webp", &webp.image()));
    let bmp = images("images/bmp/pillow-palette-13x7.bmp");
    let bmp = bmp_image(&bmp, &limits).expect("a BMP");
    assert!(builder.add_image(b"Bmp", &bmp.image()));
    let tiff = images("images/tiff/tifffile-cmyk-deflate-13x7.tif");
    let tiff = tiff_image(&tiff, &limits).expect("a TIFF");
    assert!(builder.add_image(b"Tiff", &tiff.image()));
    let jpx = images("jpx/c1-2.jp2");
    let jpx = CompressedImage {
        width: 32,
        height: 24,
        bits_per_component: 8,
        color_space: ImageColorSpace::DeviceRgb,
        filter: Some(ImageFilter::Jpx),
        data: &jpx,
        color_key_mask: None,
        soft_mask: None,
    };
    assert!(builder.add_image(b"Jpx", &ImageData::Compressed(jpx)));
    let jxr = images("jxr/bgra32.jxr");
    let jxr = jxr_image(&jxr, &limits).expect("a JPEG XR");
    assert!(builder.add_image(b"Jxr", &jxr.image()));

    builder.add_page(340.0, 260.0, |page| {
        page.fill_rect(0.0, 0.0, 340.0, 260.0, 0.9);
        page.image(b"Png", 10.0, 90.0, 120.0, 160.0);
        page.image(b"Jpeg", 140.0, 60.0, 96.0, 192.0);
        page.image(b"Gif", 250.0, 200.0, 80.0, 48.0);
        page.image(b"Webp", 40.0, 10.0, 192.0, 128.0);
        page.image(b"Bmp", 250.0, 170.0, 26.0, 14.0);
        page.image(b"Tiff", 290.0, 170.0, 26.0, 14.0);
        page.image(b"Jpx", 250.0, 110.0, 64.0, 48.0);
        page.image(b"Jxr", 240.0, 10.0, 96.0, 64.0);
    });
    builder
}

/// The document `builder` makes, where a font it does not hold is drawn from a
/// face with an `A`, three ideographs and nothing else.
fn made(what: &str, builder: DocumentBuilder) -> Document {
    let face = Arc::new(SimpleFontProvider::new(fallback_face(true, true)).substituting_symbolic());
    written_support::authored(what, builder.finish()).with_fonts(face)
}

/// Each text draws what its twin through the builder's own calls draws, pixel
/// for pixel, and reads as it reads; and a directive there is none of is an
/// error that names its line.
#[test]
fn annotated_text_renders_as_its_builder_twin() {
    type Twin = (
        &'static str,
        fn() -> DocumentBuilder,
        &'static [&'static str],
    );
    let texts: &[Twin] = &[
        ("shapes.txt", shapes, &["", "", "", ""]),
        (
            "fonts.txt",
            fonts,
            &[
                "Serifs (and a caf\u{E9})\nleaning over\nAAA\nTest\nboxes\n",
                "another face\nand an old one\n",
            ],
        ),
        #[cfg(feature = "cmap-predefined")]
        (
            "cjk.txt",
            cjk,
            // The strings have no space, and a gap between two is none.
            &["\u{65E5}\u{672C}\u{65E5}\u{672C}\n\u{65E5}\u{672C}\u{8A9E}\u{65E5}\u{672C}\n"],
        ),
        ("images.txt", images, &[""]),
    ];
    for &(name, twin, says) in texts {
        let mut builder = DocumentBuilder::new();
        let pages = builder.add_content_text(&held(name), file);
        assert_eq!(pages, Ok(says.len()), "{name}");
        let text = made(name, builder);
        let twin = made(&format!("{name}'s twin"), twin());
        assert_eq!(twin.page_count() as usize, says.len(), "{name}");
        for (index, says) in (0..).zip(says) {
            let what = format!("{name}, page {}", index + 1);
            let [page, twin] = [&text, &twin].map(|doc| doc.page(index).expect("a page"));
            assert_eq!(
                (page.media_box(), page.rotation()),
                (twin.media_box(), twin.rotation()),
                "{what}"
            );
            assert_eq!(page.text().plain_text(), *says, "{what}");
            assert_eq!(twin.text().plain_text(), *says, "{what}'s twin");
            let [drawn, twin] = [page, twin].map(|page| page.render(&RenderOptions::at_dpi(144.0)));
            assert!(drawn.warnings.is_empty(), "{what}: {:?}", drawn.warnings);
            let empty = (name, index) == ("shapes.txt", 3);
            assert_eq!(ink(&drawn) == 0, empty, "{what}");
            same_picture(drawn, twin, &what);
        }
    }

    // A build without the registry's CMaps names the font it has no codes for.
    #[cfg(not(feature = "cmap-predefined"))]
    {
        let refused = DocumentBuilder::new().add_content_text(&held("cjk.txt"), file);
        match refused.map_err(|error| error.problem) {
            Err(ContentTextProblem::Font { font, .. }) => assert_eq!(font, "STSong-Light"),
            other => panic!("a font of a collection gives {other:?}"),
        }
    }

    let unknown = DocumentBuilder::new().add_content_text(b"%@media 0 0 9 9\n1 w\n%@pgae", file);
    assert_eq!(
        unknown,
        Err(ContentTextError {
            line: 3,
            problem: ContentTextProblem::UnknownDirective {
                name: "pgae".to_owned()
            },
        })
    );
}
