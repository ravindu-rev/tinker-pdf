//! Watermarks and backgrounds on the pages of an opened document
//! (`docs/features/editing.md`, *Watermarks and backgrounds*).
//!
//! What a watermark draws is held to the picture of a page made here with the
//! same thing drawn on it directly, through a matrix worked out from where the
//! corners of the thing land. What is taken off again is held to the page as
//! it was: the same picture, the same content and the same objects.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod pagination_support;
mod pdfa_support;
mod render_support;
mod written_support;

use std::path::PathBuf;

use epub_support::typeface::{Face, Placement};
use pagination_support::{
    chars, content, drawn, objects, originals, pages, report, saved, style, DATE, SIZE,
};
use render_support::{naming_again, raw_pdf, raw_stream, same_picture};
use tinker_pdf::pagination::Parity;
use tinker_pdf::typeset::{BaseDirection, TextFont, TextStyle};
use tinker_pdf::watermark::{
    Carrier, Occasion, RecordedSource, Scale, Watermark, WatermarkError, WatermarkSource,
};
use tinker_pdf::{
    Alignment, ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, Artwork, Bitmap,
    CharacterCollection, CjkFont, DeviceSpace, Document, DocumentBuilder, ImageData, Object,
    PageBuilder, RenderOptions, SaveRefusal, StampPlacement, Stamps, Usage, WriteMode,
    WriteOptions,
};
use written_support::{authored, rewritten};

/// Three squares of pixels across and two down, every one another colour.
const PIXELS: [u8; 24 * 16 * 3] = {
    let colors = [
        [220, 30, 30],
        [30, 200, 40],
        [40, 60, 230],
        [250, 210, 0],
        [0, 180, 200],
        [160, 0, 170],
    ];
    let mut pixels = [0; 24 * 16 * 3];
    let mut at = 0;
    while at < pixels.len() {
        let (across, down) = (at / 3 % 24, at / 3 / 24);
        pixels[at] = colors[down / 8 * 3 + across / 8][at % 3];
        at += 1;
    }
    pixels
};
const IMAGE: ImageData<'static> = ImageData::Rgb8 {
    width: 24,
    height: 16,
    data: &PIXELS,
};

/// A face whose letters lean out of the boxes their advances make.
fn slanted(size: f64) -> TextStyle {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf-font/data/liberation/LiberationSerif-Italic.ttf");
    let font = TextFont::new(std::fs::read(path).expect("a committed face")).expect("a face");
    TextStyle::new(&font, size)
}

/// A face that draws its `b` two and a half ems right of where it is, and as
/// far up.
fn thrown(size: f64) -> TextStyle {
    let face = Face::new("Thrown", "ab").with_placement(Placement {
        ch: 'b',
        script: *b"DFLT",
        feature: *b"mark",
        x: 2500,
        y: 2500,
    });
    TextStyle::new(&TextFont::new(face.build()).expect("a face"), size)
}

/// A font that a document only names, which is drawn where a build has a face for it.
#[cfg(feature = "cmap-predefined")]
fn only_named(size: f64) -> TextStyle {
    let japanese = CharacterCollection {
        registry: "Adobe".to_owned(),
        ordering: "Japan1".to_owned(),
        supplement: Some(6),
    };
    let font = CjkFont::new("Mincho", &japanese).expect("a collection with a CMap");
    TextStyle::new(&TextFont::cjk(font), size)
}

/// Something to draw as a watermark, and by itself.
struct Thing {
    name: &'static str,
    of: Of,
}

enum Of {
    Text(&'static str, TextStyle, [f64; 3]),
    Image,
    Artwork(Artwork),
}

impl Thing {
    fn source(&self) -> WatermarkSource<'_> {
        match &self.of {
            Of::Text(text, style, color) => WatermarkSource::Text {
                text,
                style,
                color: Some(*color),
            },
            Of::Image => WatermarkSource::Image(&IMAGE),
            Of::Artwork(artwork) => WatermarkSource::Artwork(artwork),
        }
    }

    fn size(&self) -> [f64; 2] {
        match &self.of {
            Of::Text(text, style, _) => {
                let endless = f64::INFINITY;
                let filled = style.fill(text, endless, endless, Alignment::Left);
                [filled.width(), filled.height()]
            }
            Of::Image => [24.0, 16.0],
            Of::Artwork(artwork) => artwork.size().into(),
        }
    }

    /// Draws it on a page of a document being made, `matrix` taking its lower
    /// left corner and its two sides to where they are to be.
    fn draw(&self, builder: &mut DocumentBuilder, page: &mut PageBuilder, matrix: [f64; 6]) {
        let [width, height] = self.size();
        let [a, b, c, d, e, f] = matrix;
        page.raw(format!("q {a} {b} {c} {d} {e} {f} cm\n").as_bytes());
        match &self.of {
            Of::Text(text, style, [r, g, b]) => {
                let endless = f64::INFINITY;
                let filled = style.fill(text, width, endless, Alignment::Center);
                assert!(page.set_fill_rgb(*r, *g, *b));
                let hung = [1.0, 0.0, 0.0, 1.0, 0.0, height];
                assert!(filled.draw(builder, page, hung));
            }
            Of::Image | Of::Artwork(_) => page.image(b"Thing", 0.0, 0.0, width, height),
        }
        page.raw(b"Q\n");
    }

    fn register(&self, builder: &mut DocumentBuilder) {
        assert!(match &self.of {
            Of::Text(..) => true,
            Of::Image => builder.add_image(b"Thing", &IMAGE),
            Of::Artwork(artwork) => artwork.add_to(builder, b"Thing"),
        });
    }
}

/// A text of two lines, one that draws far out of its line, an image, a page
/// that is turned and cropped, and an SVG.
fn things() -> Vec<Thing> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 120.0, |page| {
        assert!(page.set_fill_rgb(0.1, 0.4, 0.8));
        page.raw(b"30 30 70 50 re f\n");
        page.fill_rect(60.0, 50.0, 80.0, 40.0, 0.7);
    });
    let paper = authored("a page to draw as a watermark", builder.finish());
    let mut editor = paper.editor();
    assert!(editor.set_crop_box(0, 20.0, 20.0, 160.0, 100.0));
    assert!(editor.rotate_page(0, 90));
    let paper = saved("the same, turned", &paper, &editor, WriteMode::Rewrite);
    #[cfg(feature = "svg")]
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60">
        <path d="M4 4 L76 20 L30 56 Z" fill="#c33"/><circle cx="50" cy="30" r="12"/></svg>"##;
    let artwork = |artwork: Option<Artwork>| Of::Artwork(artwork.expect("artwork"));
    let of: Vec<(&'static str, Of)> = vec![
        (
            "a text",
            Of::Text("fluff\u{2029}of", slanted(40.0), [0.8, 0.2, 0.1]),
        ),
        (
            "a text far out of its line",
            Of::Text("aba", thrown(20.0), [0.1, 0.5, 0.2]),
        ),
        ("an image", Of::Image),
        ("a page", artwork(Artwork::page(&paper, 0))),
        #[cfg(feature = "svg")]
        ("an SVG", artwork(Artwork::svg(svg))),
    ];
    let things = of.into_iter().map(|(name, of)| Thing { name, of });
    things.collect()
}

/// What takes a thing of `size` to where `mark` has it on a page of `page`'s
/// size: from where its corners come to, scaled and turned about the origin.
fn matrix(mark: &Watermark, size: [f64; 2], page: [f64; 2]) -> [f64; 6] {
    let (sin, cos) = mark.rotation.to_radians().sin_cos();
    let whole = |value: f64| if value.abs() < 1e-12 { 0.0 } else { value };
    let (sin, cos) = (whole(sin), whole(cos));
    let [w, h] = size;
    let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    let across = corners.map(|(x, y)| cos * x - sin * y);
    let up = corners.map(|(x, y)| sin * x + cos * y);
    // Where the box around them starts on each axis, and how far it goes.
    let least = |of: [f64; 4]| of.into_iter().fold(f64::INFINITY, f64::min);
    let most = |of: [f64; 4]| of.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let low = [least(across), least(up)];
    let extent = [most(across) - low[0], most(up) - low[1]];
    let times = match mark.scale {
        Scale::Times(times) => times,
        Scale::Within(part) => (part * page[0] / extent[0]).min(part * page[1] / extent[1]),
        // Of things that stand upright or on their side.
        Scale::Cover => (page[0] / extent[0]).max(page[1] / extent[1]),
    };
    let at = [0, 1].map(|axis: usize| {
        let room = page[axis] - times * extent[axis];
        mark.at[axis] * room + mark.offset[axis] - times * low[axis]
    });
    let (cos, sin) = (times * cos, times * sin);
    [cos, sin, -sin, cos, at[0], at[1]]
}

/// A page of [`SIZE`] with something on it, and `thing` through `matrix` over
/// it or under it where one is given.
fn sheet(thing: &Thing, laid: Option<(StampPlacement, [f64; 6])>) -> Document {
    let mut builder = DocumentBuilder::new();
    thing.register(&mut builder);
    let mut page = builder.begin_page(SIZE.0, SIZE.1);
    if let Some((StampPlacement::Under, matrix)) = laid {
        thing.draw(&mut builder, &mut page, matrix);
    }
    page.fill_rect(0.0, 180.0, 300.0, 24.0, 0.8);
    page.raw(b"0 0 1 RG 6 w 20 20 m 280 380 l S\n");
    if let Some((StampPlacement::Over, matrix)) = laid {
        thing.draw(&mut builder, &mut page, matrix);
    }
    builder.push_page(page);
    authored("a page with a thing on it", builder.finish())
}

fn over() -> Carrier {
    Carrier::Content {
        placement: StampPlacement::Over,
        layer: None,
    }
}

fn under() -> Carrier {
    Carrier::Content {
        placement: StampPlacement::Under,
        layer: None,
    }
}

/// How far two pictures of one size are apart at the most, in a channel.
fn apart(a: &Bitmap, b: &Bitmap) -> u8 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let pairs = a.data.iter().zip(&b.data);
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// **A watermark is drawn where its settings say, whatever it shows and
/// whatever draws it, and taken off it leaves the page as it was.**
#[test]
fn watermarks_place_and_remove() {
    let settings = |scale, rotation, at, offset| Watermark {
        scale,
        rotation,
        at,
        offset,
        ..Watermark::new(DATE)
    };
    let laid = [
        settings(Scale::Times(1.0), 0.0, [0.5, 0.5], [0.0, 0.0]),
        settings(Scale::Times(1.5), 90.0, [0.0, 1.0], [12.0, -9.0]),
        settings(Scale::Within(0.8), 33.0, [0.5, 0.25], [0.0, 0.0]),
        settings(Scale::Within(0.5), -45.0, [1.0, 0.0], [-10.0, 10.0]),
        settings(Scale::Cover, 0.0, [0.5, 1.0], [0.0, 0.0]),
        settings(Scale::Cover, 270.0, [0.0, 0.5], [0.0, 0.0]),
        settings(Scale::Times(2.0), 180.0, [0.5, 0.0], [3.0, 40.0]),
    ];
    for thing in things() {
        let plain = sheet(&thing, None);
        let page = drawn(&plain, 0);
        for mark in &laid {
            let matrix = matrix(mark, thing.size(), SIZE.into());
            for (carrier, placement) in [
                (over(), StampPlacement::Over),
                (under(), StampPlacement::Under),
                (Carrier::Annotation, StampPlacement::Over),
            ] {
                let what = format!(
                    "{}, {:?}, {}°, {carrier:?}",
                    thing.name, mark.scale, mark.rotation
                );
                let twin = drawn(&sheet(&thing, Some((placement, matrix))), 0);
                let mut mark = mark.clone();
                mark.carrier = carrier;
                let mut editor = plain.editor();
                let done = mark.add(&mut editor, thing.source()).expect("it is drawn");
                assert_eq!((done.pages, done.missing), (vec![0], vec![]), "{what}");
                let made = saved(&what, &plain, &editor, WriteMode::Rewrite);
                let opaque = drawn(&made, 0);
                assert!(apart(&opaque, &page) > 40, "{what} is not seen");
                assert!(apart(&opaque, &twin) <= 1, "{what}");

                // Seen through, it is as far on the way from the page without
                // it to the page with it, whatever it draws twice.
                mark.opacity = 0.3;
                let mut editor = plain.editor();
                mark.add(&mut editor, thing.source()).expect("it is drawn");
                let faded = saved(&what, &plain, &editor, WriteMode::Rewrite);
                let faded = drawn(&faded, 0);
                let both = page.data.iter().zip(&opaque.data);
                for (at, ((without, with), found)) in both.zip(&faded.data).enumerate() {
                    let (without, with) = (f64::from(*without), f64::from(*with));
                    let expected = without + 0.3 * (with - without);
                    let off = (f64::from(*found) - expected).abs();
                    assert!(off <= 2.0, "{what}: {found} for {expected} at {at}");
                }

                let mut editor = made.editor();
                for recorded in Watermark::recorded(&editor) {
                    recorded.remove(&mut editor);
                }
                let restored = saved(&what, &made, &editor, WriteMode::Rewrite);
                same_picture(drawn(&restored, 0), drawn(&plain, 0), &what);
                assert_eq!(objects(&restored), objects(&plain), "{what}");
            }
        }
    }
}

/// A text in a font that the document only names is a watermark whether or not this build has a
/// face for it: each letter is where it is on a page that has the text itself, and where the build
/// draws it, it is drawn whole.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_text_in_a_font_that_is_only_named_is_a_watermark() {
    let thing = Thing {
        name: "a text in a font that is only named",
        of: Of::Text("草案 A", only_named(40.0), [0.8, 0.1, 0.1]),
    };
    let plain = sheet(&thing, None);
    for (scale, rotation) in [(Scale::Times(1.0), 0.0), (Scale::Within(0.8), 33.0)] {
        for carrier in [over(), Carrier::Annotation] {
            let mark = Watermark {
                scale,
                rotation,
                carrier,
                ..Watermark::new(DATE)
            };
            let what = format!("{scale:?}, {rotation}°, {:?}", mark.carrier);
            let matrix = matrix(&mark, thing.size(), SIZE.into());
            let twin = sheet(&thing, Some((StampPlacement::Over, matrix)));
            let mut editor = plain.editor();
            let done = mark.add(&mut editor, thing.source()).expect("it is drawn");
            assert_eq!((done.pages, done.missing), (vec![0], vec![]), "{what}");
            let made = saved(&what, &plain, &editor, WriteMode::Rewrite);
            assert!(apart(&drawn(&made, 0), &drawn(&twin, 0)) <= 1, "{what}");
            if mark.carrier == Carrier::Annotation {
                continue;
            }
            let (letters, expected) = (chars(&made, 0), chars(&twin, 0));
            assert_eq!((letters.len(), expected.len()), (4, 4), "{what}");
            for (letter, expected) in letters.iter().zip(&expected) {
                assert_eq!(letter.text, expected.text, "{what}");
                let (x, y) = (
                    letter.origin.0 - expected.origin.0,
                    letter.origin.1 - expected.origin.1,
                );
                assert!(
                    x.abs() < 1e-3 && y.abs() < 1e-3,
                    "{what}: {letter:?} for {expected:?}"
                );
            }
        }
    }
}

/// It stands as the page is shown, whatever turn and crop box the page has.
#[test]
fn a_watermark_stands_as_the_page_is_shown() {
    let blank = |label: &str, (width, height): (f64, f64)| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(width, height, |_| {});
        authored(label, builder.finish())
    };
    let thing = &things()[0];
    for carrier in [over(), under(), Carrier::Annotation] {
        let mark = Watermark {
            carrier,
            rotation: 20.0,
            at: [0.2, 0.9],
            offset: [5.0, -5.0],
            ..Watermark::new(DATE)
        };
        let marked = |document: &Document, what: &str| {
            let mut editor = document.editor();
            mark.add(&mut editor, thing.source()).expect("it is drawn");
            drawn(&saved(what, document, &editor, WriteMode::Rewrite), 0)
        };
        let twin = marked(&blank("a page upright", SIZE), "a page upright, marked");
        for turn in [0, 90, 180, 270] {
            let (across, up) = match turn {
                0 | 180 => SIZE,
                _ => (SIZE.1, SIZE.0),
            };
            let document = blank("a page to turn", (across + 40.0, up + 60.0));
            let mut editor = document.editor();
            assert!(editor.set_crop_box(0, 10.0, 25.0, 10.0 + across, 25.0 + up));
            assert!(editor.rotate_page(0, turn));
            let what = format!("a page turned by {turn}");
            let turned = saved(&what, &document, &editor, WriteMode::Rewrite);
            let found = marked(&turned, &format!("{what}, marked"));
            assert!(apart(&found, &twin) <= 1, "{what}: {:?}", mark.carrier);
        }
    }
}

/// What covers a page at an angle covers all of it.
#[test]
fn a_background_covers_the_page() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(SIZE.0, SIZE.1, |_| {});
    builder.add_page(500.0, 90.0, |_| {});
    let document = authored("two empty pages", builder.finish());
    let ground = ImageData::Rgb8 {
        width: 1,
        height: 1,
        data: &[10, 90, 200],
    };
    for rotation in [0.0, 17.0, 45.0, 90.0, 111.0, 300.0] {
        let mut mark = Watermark::background(DATE);
        mark.rotation = rotation;
        let mut editor = document.editor();
        let source = WatermarkSource::Image(&ground);
        mark.add(&mut editor, source).expect("it is drawn");
        let what = format!("a background at {rotation}");
        let made = saved(&what, &document, &editor, WriteMode::Rewrite);
        for index in 0..2 {
            let picture = drawn(&made, index);
            // The pixels at the edge of the page are the page's as well.
            let pixels = picture.data.chunks_exact(picture.components());
            assert!(pixels.clone().all(|pixel| pixel == [10, 90, 200]), "{what}");
        }
        // It says what it is, and that it is at every edge.
        let list = content(&made, 0).replace(" /", "/");
        let list = list.lines().find(|line| line.starts_with("/Artifact"));
        let list = list.expect("an artifact").to_owned();
        assert!(
            list.starts_with("/Artifact <</Type/Background/Attached [/Left/Bottom/Right/Top]/BBox"),
            "{list}"
        );
    }
}

/// The dictionary of the one annotation page `index` has.
fn annotation(document: &Document, index: u32) -> tinker_pdf::Dict {
    let cos = document.cos();
    let page = tinker_pdf_cos::pages::at(cos, index).expect("the page");
    let page = cos.get(page.reference).expect("the page's object");
    let list = cos.resolve_key(page.as_dict().expect("a page"), cos.intern(b"Annots"));
    let [annotation] = list.as_array().expect("annotations") else {
        panic!("{list:?}");
    };
    let annotation = cos.resolve(annotation);
    annotation.as_dict().expect("an annotation").clone()
}

/// The numbers of an array that is at `path` in `dict`.
fn numbers(document: &Document, dict: &tinker_pdf::Dict, path: &[&str]) -> Vec<f64> {
    let cos = document.cos();
    let mut object = Object::Dict(dict.clone());
    for key in path {
        let next = cos.resolve_key(
            object.as_dict().expect("a dictionary"),
            cos.intern(key.as_bytes()),
        );
        object = next.as_ref().clone();
    }
    match &object {
        Object::Array(items) => items.iter().filter_map(Object::as_number).collect(),
        other => other.as_number().into_iter().collect(),
    }
}

/// **A watermark annotation says where it is to be on paper of another size**:
/// at the same part of it, as far from there in points, and as large. The
/// place is read as 12.5.6.22 has a reader work it out, and on paper as large
/// as the page's media it is where `/Rect` is.
#[test]
fn an_annotation_is_placed_on_paper_of_any_size() {
    let mut mark = Watermark {
        carrier: Carrier::Annotation,
        scale: Scale::Times(2.5),
        at: [1.0, 0.25],
        offset: [-7.0, 4.0],
        ..Watermark::new(DATE)
    };
    // As large as the image is, turned as it is.
    for (rotation, (wide, high)) in [(0.0, (60.0, 40.0)), (90.0, (40.0, 60.0))] {
        mark.rotation = rotation;
        let document = report("a page to print", 1, false);
        let mut editor = document.editor();
        let source = WatermarkSource::Image(&IMAGE);
        mark.add(&mut editor, source).expect("it is drawn");
        let made = saved(
            "a page to print, marked",
            &document,
            &editor,
            WriteMode::Rewrite,
        );
        let dict = annotation(&made, 0);
        let rect = numbers(&made, &dict, &["Rect"]);
        // Its box is larger than the image, by as much at every side.
        let beyond = 60.0 / 8.0;
        let on = |(width, height): (f64, f64)| {
            let print = |key: &str| numbers(&made, &dict, &["FixedPrint", key]);
            let matrix = print("Matrix");
            assert_eq!(matrix[..4], [1.0, 0.0, 0.0, 1.0]);
            let left = matrix[4] + print("H")[0] * width;
            let low = matrix[5] + print("V")[0] * height;
            let extent = [rect[2] - rect[0], rect[3] - rect[1]];
            [left, low, left + extent[0], low + extent[1]]
        };
        let near = |found: &[f64], expected: [f64; 4]| {
            let off = found.iter().zip(expected).map(|(a, b)| (a - b).abs());
            assert!(
                off.fold(0.0, f64::max) < 1e-4,
                "{found:?} is not {expected:?}"
            );
        };
        let expected = |(width, height): (f64, f64)| {
            let (left, low) = (width - wide - 7.0, 0.25 * (height - high) + 4.0);
            let (right, top) = (left + wide + beyond, low + high + beyond);
            [left - beyond, low - beyond, right, top]
        };
        near(&rect, expected(SIZE));
        for paper in [SIZE, (595.0, 842.0), (200.0, 900.0)] {
            // The rectangle's far side is at the paper's far side, and it is
            // as far up as a quarter of the paper is, not of what is left.
            let found = on(paper);
            let mut wanted = expected(SIZE);
            let moved = [paper.0 - SIZE.0, 0.25 * (paper.1 - SIZE.1)];
            for (side, by) in wanted
                .iter_mut()
                .zip([moved[0], moved[1], moved[0], moved[1]])
            {
                *side += by;
            }
            near(&found, wanted);
        }
    }
}

/// **Taken off, it leaves every page as it was**, whatever drew it: the same
/// picture to the byte, the same content, and in a file written anew the
/// objects and the layers it had.
#[test]
fn removal_restores_every_page() {
    let layered = |placement| Carrier::Content {
        placement,
        layer: Some("Draft".to_owned()),
    };
    let style = style();
    let text = WatermarkSource::Text {
        text: "DRAFT",
        style: &style,
        color: None,
    };
    for (carrier, occasion) in [
        (over(), Occasion::Always),
        (under(), Occasion::Viewed),
        (layered(StampPlacement::Over), Occasion::Always),
        (layered(StampPlacement::Under), Occasion::Printed),
        (Carrier::Annotation, Occasion::Always),
    ] {
        for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
            let mark = Watermark {
                carrier: carrier.clone(),
                occasion,
                rotation: 45.0,
                scale: Scale::Within(0.9),
                opacity: 0.4,
                ..Watermark::new(DATE)
            };
            for (name, original) in originals() {
                let count = original.page_count();
                let mut editor = original.editor();
                mark.add(&mut editor, text).expect("it is drawn");
                let marked = saved(&format!("{name} marked"), &original, &editor, mode);
                let mut editor = marked.editor();
                let [recorded] = <[_; 1]>::try_from(Watermark::recorded(&editor)).expect("one");
                assert_eq!(recorded.settings, mark, "{name}");
                assert_eq!(recorded.pages, (0..count).collect::<Vec<u32>>(), "{name}");
                recorded.remove(&mut editor);
                let restored = saved(&format!("{name} restored"), &marked, &editor, mode);
                assert!(Watermark::recorded(&restored.editor()).is_empty());
                assert_eq!(restored.layers(), original.layers(), "{name}");
                for index in 0..count {
                    let what = format!("{name}, page {index}, {carrier:?}");
                    same_picture(drawn(&restored, index), drawn(&original, index), &what);
                    assert_eq!(
                        content(&restored, index),
                        content(&original, index),
                        "{what}"
                    );
                }
                if mode == WriteMode::Rewrite {
                    assert_eq!(
                        objects(&restored),
                        objects(&original),
                        "{name}, {carrier:?}"
                    );
                }
            }
        }
    }
}

/// What a document's pages have is read back as it was put there, one for each
/// time, with what it shows.
#[test]
fn what_was_laid_is_read_back() {
    let document = report("a document to mark twice", 5, false);
    let mut editor = document.editor();
    let text = Watermark {
        pages: pages(1, 3, Parity::Even),
        carrier: Carrier::Content {
            placement: StampPlacement::Under,
            layer: Some("Entwürfe".to_owned()),
        },
        occasion: Occasion::Printed,
        scale: Scale::Within(0.75),
        rotation: -30.5,
        at: [0.25, 1.0],
        offset: [-4.5, 0.0],
        opacity: 0.125,
        date: DATE,
    };
    let style = style()
        .with_direction(BaseDirection::RightToLeft)
        .with_leading(14.0);
    let source = WatermarkSource::Text {
        text: "Nicht kopieren\u{2029}日本",
        style: &style,
        color: Some([0.5, 0.0, 0.25]),
    };
    let done = text.add(&mut editor, source).expect("it is drawn");
    assert_eq!(done.pages, [1, 3]);
    assert_eq!(done.missing, ['日', '本']);
    let image = Watermark {
        carrier: Carrier::Annotation,
        occasion: Occasion::Viewed,
        scale: Scale::Times(3.0),
        ..Watermark::new(DATE)
    };
    image
        .add(&mut editor, WatermarkSource::Image(&IMAGE))
        .expect("it is drawn");
    let paper = Artwork::page(&document, 0).expect("a page");
    let ground = Watermark::background(DATE);
    ground
        .add(&mut editor, WatermarkSource::Artwork(&paper))
        .expect("it is drawn");

    let made = saved("a document marked", &document, &editor, WriteMode::Rewrite);
    let recorded = Watermark::recorded(&made.editor());
    let of = |settings: &Watermark| {
        let found = recorded
            .iter()
            .find(|recorded| recorded.settings == *settings);
        found.unwrap_or_else(|| panic!("{settings:?} is none of {recorded:?}"))
    };
    assert_eq!(recorded.len(), 3);
    assert_eq!(of(&text).pages, [1, 3]);
    let RecordedSource::Text {
        text: said,
        style: set,
        color,
    } = &of(&text).shows
    else {
        panic!("{:?}", of(&text).shows);
    };
    assert_eq!(said, "Nicht kopieren\u{2029}日本");
    assert_eq!((set.size, set.leading), (10.0, Some(14.0)));
    assert_eq!(set.direction, BaseDirection::RightToLeft);
    assert_eq!(*color, Some([0.5, 0.0, 0.25]));
    assert_eq!(of(&image).pages, [0, 1, 2, 3, 4]);
    assert_eq!(of(&image).shows, RecordedSource::Image);
    assert_eq!(of(&ground).shows, RecordedSource::Artwork);
}

/// **A watermark is changed where it is**: drawn otherwise with what it shows
/// as it was, or showing something else, over and under what it was over and
/// under, and nothing of what it was is left in the file.
#[test]
fn a_watermark_is_changed_where_it_is() {
    let thing = &things()[0];
    let plain = report("a report to mark", 3, false);
    let laid = |mark: &Watermark, source: WatermarkSource<'_>| {
        let mut editor = plain.editor();
        mark.add(&mut editor, source).expect("it is drawn");
        saved(
            "the report marked once",
            &plain,
            &editor,
            WriteMode::Rewrite,
        )
    };
    let mut first = Watermark::new(DATE);
    first.carrier = Carrier::Content {
        placement: StampPlacement::Over,
        layer: Some("Draft".to_owned()),
    };
    first.pages = pages(0, 1, Parity::All);
    let marked = laid(&first, thing.source());

    let changed = |edit: fn(&mut Watermark)| {
        let mut mark = first.clone();
        edit(&mut mark);
        mark
    };
    let cases = [
        changed(|mark| (mark.rotation, mark.opacity) = (30.0, 0.5)),
        changed(|mark| mark.pages = pages(1, 2, Parity::All)),
        changed(|mark| mark.scale = Scale::Cover),
        changed(|mark| mark.occasion = Occasion::Viewed),
        changed(|mark| mark.carrier = under()),
        changed(|mark| mark.carrier = over()),
        changed(|mark| mark.carrier = Carrier::Annotation),
        changed(|mark| mark.pages = pages(7, None, Parity::All)),
    ];
    for mark in cases {
        for source in [None, Some(WatermarkSource::Image(&IMAGE))] {
            let what = format!("{mark:?}, {}", source.is_some());
            let mut editor = marked.editor();
            let recorded = Watermark::recorded(&editor).pop().expect("one");
            let done = recorded
                .replace(&mut editor, &mark, source)
                .expect("it is drawn");
            let made = saved(
                "the report marked anew",
                &marked,
                &editor,
                WriteMode::Rewrite,
            );
            let twin = laid(&mark, source.unwrap_or(thing.source()));
            let on: Vec<u32> = mark.pages.of(3).collect();
            assert_eq!(done.pages, on, "{what}");
            let recorded = Watermark::recorded(&made.editor());
            assert_eq!(recorded.len(), usize::from(!on.is_empty()), "{what}");
            for index in 0..3 {
                same_picture(drawn(&made, index), drawn(&twin, index), &what);
            }
            assert_eq!(objects(&made), objects(&twin), "{what}");
            let named = |document: &Document| {
                let layers = document.layers().into_iter();
                layers
                    .map(|layer| (layer.name, layer.visible))
                    .collect::<Vec<_>>()
            };
            assert_eq!(named(&made), named(&twin), "{what}");
        }
    }

    // What was laid over it since is over it still, and the layer a reader
    // knows stays the one it is.
    let mut editor = marked.editor();
    let mut stamps = Stamps::new(&editor).expect("it reads");
    assert!(stamps.draw(0, StampPlacement::Over, |_, page| {
        page.fill_rect(0.0, 150.0, SIZE.0, 100.0, 0.9);
    }));
    assert!(stamps.apply(&mut editor));
    let layer = marked.layers();
    let recorded = Watermark::recorded(&editor).pop().expect("one");
    let mark = changed(|mark| (mark.scale, mark.opacity) = (Scale::Within(1.0), 1.0));
    recorded
        .replace(&mut editor, &mark, None)
        .expect("it is drawn");
    let made = saved("the report covered", &marked, &editor, WriteMode::Rewrite);
    assert_eq!(made.layers(), layer);
    let picture = drawn(&made, 0);
    let row = |y: usize| {
        let row = picture
            .data
            .chunks_exact(picture.stride)
            .nth(y)
            .expect("a row");
        row.iter().filter(|value| **value != 230).count()
    };
    // Four rows in from the cover's edges, which may share theirs.
    assert!(
        (154..246).all(|y| row(y) == 0),
        "it is drawn over the cover"
    );
}

/// A document that has the page at two places has it on the one that was
/// asked for.
#[test]
fn a_page_at_several_places_is_marked_at_one() {
    let document = naming_again(&report("a report of two", 2, false), &[0, 1, 0]);
    let mut mark = Watermark::new(DATE);
    mark.pages = pages(2, None, Parity::All);
    mark.scale = Scale::Times(5.0);
    for carrier in [over(), Carrier::Annotation] {
        mark.carrier = carrier;
        let mut editor = document.editor();
        let source = WatermarkSource::Image(&IMAGE);
        mark.add(&mut editor, source).expect("it is drawn");
        let output = editor.save(&WriteOptions::default());
        let made = rewritten(
            "a report marked at one place",
            document.cos().bytes().to_vec(),
            output,
        );
        let marked: Vec<bool> = (0..3)
            .map(|index| apart(&drawn(&made, index), &drawn(&document, index)) > 40)
            .collect();
        assert_eq!(marked, [false, false, true], "{:?}", mark.carrier);
    }
}

/// Settings nothing can be drawn with and sources that show nothing are
/// refused, and nothing is changed.
#[test]
fn a_watermark_that_cannot_be_drawn_is_refused() {
    let document = report("a report not to mark", 2, false);
    let style = style();
    let refused = |mark: &Watermark, source: WatermarkSource<'_>| {
        let mut editor = document.editor();
        let refusal = mark.add(&mut editor, source).expect_err("it is refused");
        assert!(!editor.is_dirty(), "{refusal}");
        refusal
    };
    let image = WatermarkSource::Image(&IMAGE);
    type Setting = (&'static str, fn(&mut Watermark));
    let settings: [Setting; 11] = [
        ("opacity", |mark| mark.opacity = 1.1),
        ("opacity", |mark| mark.opacity = -0.1),
        ("opacity", |mark| mark.opacity = f64::NAN),
        ("rotation", |mark| mark.rotation = f64::INFINITY),
        ("place", |mark| mark.at = [0.5, 1.5]),
        ("place", |mark| mark.at = [f64::NAN, 0.5]),
        ("offset", |mark| mark.offset = [f64::NAN, 0.0]),
        ("scale", |mark| mark.scale = Scale::Times(0.0)),
        ("scale", |mark| mark.scale = Scale::Within(-1.0)),
        ("scale", |mark| mark.scale = Scale::Within(f64::NAN)),
        ("scale", |mark| mark.scale = Scale::Times(f64::MAX)),
    ];
    for (which, edit) in settings {
        let mut mark = Watermark::new(DATE);
        edit(&mut mark);
        match refused(&mark, image) {
            WatermarkError::Setting(found) => assert_eq!(found, which, "{mark:?}"),
            other => panic!("{other} for {mark:?}"),
        }
    }
    let text = |text, style| WatermarkSource::Text {
        text,
        style,
        color: None,
    };
    let none = TextStyle::new(&style.fonts[0], 0.0);
    #[cfg(feature = "cmap-predefined")]
    let named = only_named(40.0);
    let vast = TextStyle::new(&style.fonts[0], f64::MAX);
    let short = ImageData::Rgb8 {
        width: 24,
        height: 16,
        data: &PIXELS[..9],
    };
    let mark = Watermark::new(DATE);
    for source in [
        text("", &style),
        text(" \n ", &style),
        #[cfg(feature = "cmap-predefined")]
        text(" \u{3000} ", &named),
        text("DRAFT", &none),
        text("DRAFT", &vast),
        WatermarkSource::Image(&short),
        WatermarkSource::Image(&ImageData::Jpeg(b"no JPEG")),
    ] {
        let refusal = refused(&mark, source);
        assert!(matches!(refusal, WatermarkError::Source), "{refusal}");
    }

    // For pages the document does not have there is nothing to do.
    let mut mark = Watermark::new(DATE);
    mark.pages = pages(2, None, Parity::All);
    let mut editor = document.editor();
    let done = mark.add(&mut editor, image).expect("nothing to do");
    assert!(done.pages.is_empty() && !editor.is_dirty());
}

/// **What the document claims of itself stays true**: a watermark its part of
/// ISO 19005, or ISO 14289-1, does not allow is refused, and with any other it
/// breaks no rule it kept.
#[test]
fn a_watermark_keeps_what_the_document_claims() {
    let archival = |part: ArchivalPart, intent: bool| {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level: (part != ArchivalPart::Four).then_some(ArchivalLevel::B),
            destination_profile: pdfa_support::srgb_like(),
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        builder.add_page(SIZE.0, SIZE.1, |page| {
            // A colour of a device is none without an intent to say whose.
            if intent {
                page.fill_rect(9.0, 9.0, 9.0, 9.0, 0.5);
            }
        });
        let made = builder.finish_archival().expect("nothing is refused");
        let document = authored("an archival page", made);
        if intent {
            return document;
        }
        let mut editor = document.editor();
        let key = editor.intern(b"OutputIntents");
        assert!(editor.update_catalog(|catalog| {
            let mut left = tinker_pdf::Dict::new();
            for (name, value) in catalog.iter().filter(|(name, _)| *name != key) {
                left.insert(*name, value.clone());
            }
            *catalog = left;
        }));
        saved("one with no intent", &document, &editor, WriteMode::Rewrite)
    };
    let layered = Carrier::Content {
        placement: StampPlacement::Over,
        layer: Some("Draft".to_owned()),
    };
    let style = style();
    let source = WatermarkSource::Text {
        text: "KEPT",
        style: &style,
        color: Some([0.2, 0.4, 0.6]),
    };
    let lay = |document: &Document, carrier: &Carrier, occasion, opacity| {
        let mark = Watermark {
            carrier: carrier.clone(),
            occasion,
            opacity,
            ..Watermark::new(DATE)
        };
        let mut editor = document.editor();
        let done = mark.add(&mut editor, source);
        if let Err(refusal) = done {
            assert!(!editor.is_dirty());
            return Err(refusal);
        }
        let made = saved(
            "an archival page marked",
            document,
            &editor,
            WriteMode::Rewrite,
        );
        let verdict = made.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        Ok(made)
    };
    let clause = |refused: Result<Document, WatermarkError>| match refused {
        Err(WatermarkError::Claim { standard, clause }) => format!("{standard} {clause}"),
        Err(WatermarkError::Refused(refusals)) => format!("{refusals:?}"),
        Err(other) => panic!("{other}"),
        Ok(_) => "allowed".to_owned(),
    };
    let feature = "ca";
    let transparency = format!("{:?}", [ArchivalRefusal::Transparency { feature }]);
    let layers = format!("{:?}", [ArchivalRefusal::OptionalContent]);
    let allowed = "allowed".to_owned();
    use ArchivalPart::{Four, One, Three, Two};
    use Occasion::{Always, Printed, Viewed};
    for (part, carrier, occasion, opacity, expected) in [
        (One, over(), Always, 1.0, allowed.clone()),
        (One, over(), Always, 0.5, transparency),
        (One, over(), Viewed, 1.0, layers.clone()),
        (One, layered.clone(), Always, 1.0, layers),
        (
            One,
            Carrier::Annotation,
            Always,
            1.0,
            "ISO 19005-1 6.5.2".to_owned(),
        ),
        (Two, under(), Always, 0.5, allowed.clone()),
        (Two, layered.clone(), Always, 1.0, allowed.clone()),
        (
            Two,
            layered.clone(),
            Printed,
            1.0,
            "ISO 19005-2 6.9".to_owned(),
        ),
        (Three, over(), Viewed, 1.0, "ISO 19005-3 6.9".to_owned()),
        (Two, Carrier::Annotation, Always, 0.5, allowed.clone()),
        (
            Two,
            Carrier::Annotation,
            Printed,
            1.0,
            "ISO 19005-2 6.3.2".to_owned(),
        ),
        (
            Three,
            Carrier::Annotation,
            Viewed,
            1.0,
            "ISO 19005-3 6.3.2".to_owned(),
        ),
        (Four, layered, Printed, 0.5, allowed),
        (
            Four,
            Carrier::Annotation,
            Printed,
            1.0,
            "ISO 19005-4 6.3.2".to_owned(),
        ),
    ] {
        let document = archival(part, true);
        let found = clause(lay(&document, &carrier, occasion, opacity));
        assert_eq!(found, expected, "{part:?}, {carrier:?}, {occasion:?}");
    }
    // With no output intent nothing says what colours it is blended in.
    let refused = clause(lay(&archival(Two, false), &over(), Always, 0.5));
    assert!(refused.contains("Transparency"), "{refused}");

    // Every annotation of a document that claims to be PDF/UA-1 is in its
    // structure, and what is no part of what it says is in none; PDF/UA-2 lets
    // it be outside.
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        findings.map(|finding| finding.kind).collect::<Vec<_>>()
    };
    for part in [1, 2] {
        let document = accessible(part);
        assert!(kinds(&document).is_empty(), "{:?}", kinds(&document));
        for carrier in [over(), under(), Carrier::Annotation] {
            let mut mark = Watermark::new(DATE);
            mark.carrier = carrier;
            let mut editor = document.editor();
            let done = mark.add(&mut editor, source);
            if part == 1 && mark.carrier == Carrier::Annotation {
                let clause = clause(done.map(|_| document));
                assert_eq!(clause, "ISO 14289-1 7.18.1");
                assert!(!editor.is_dirty());
                break;
            }
            done.expect("it is an artifact");
            let made = saved(
                "an accessible page marked",
                &document,
                &editor,
                WriteMode::Rewrite,
            );
            assert!(kinds(&made).is_empty(), "{part}: {:?}", kinds(&made));
        }
    }
}

/// A page that keeps to PDF/UA of `part`, and claims to.
fn accessible(part: u8) -> Document {
    let revised = if part == 2 {
        " pdfuaid:rev=\"2024\""
    } else {
        ""
    };
    let packet = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""
 xmlns:pdfuaid="http://www.aiim.org/pdfua/ns/id/" xmlns:dc="http://purl.org/dc/elements/1.1/"
 pdfuaid:part="{part}"{revised}><dc:title><rdf:Alt><rdf:li xml:lang="x-default">A page</rdf:li>
</rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>"#
    );
    let version = if part == 2 { "/Version /2.0" } else { "" };
    let objects = [
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R /StructTreeRoot 6 0 R {version} \
             /MarkInfo << /Marked true >> /Lang (en) \
             /ViewerPreferences << /DisplayDocTitle true >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R >>".to_vec(),
        raw_stream("", b"/Artifact BMC 20 20 40 40 re f EMC"),
        raw_stream("/Type /Metadata /Subtype /XML", packet.as_bytes()),
        b"<< /Type /StructTreeRoot /K 7 0 R >>".to_vec(),
        b"<< /Type /StructElem /S /Document /P 6 0 R >>".to_vec(),
    ];
    Document::open(raw_pdf(&objects)).expect("it opens")
}

/// A watermark that shows a page of an encrypted document is its plaintext,
/// and the editor knows it.
#[test]
fn a_watermark_of_an_encrypted_document_is_known_for_it() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join("encrypted-aes256.pdf");
    let sealed = Document::open(std::fs::read(path).expect("the fixture")).expect("it opens");
    sealed.authenticate("open-sesame").expect("its password");
    let document = report("a page for a letterhead", 1, false);
    for (source, refused) in [
        (&document, None),
        (&sealed, Some(SaveRefusal::WouldDecrypt)),
    ] {
        let artwork = Artwork::page(source, 0).expect("a page");
        let mut editor = document.editor();
        Watermark::background(DATE)
            .add(&mut editor, WatermarkSource::Artwork(&artwork))
            .expect("it is put on");
        let answer = editor.check_save(&WriteOptions::default());
        assert_eq!(answer.err(), refused);
    }
}

/// **What is to be seen on one occasion alone is drawn by a render for that
/// occasion and by no other**, a layer and an annotation alike, and what says
/// nothing of occasions by all.
#[test]
fn usage_is_honoured() {
    let plain = report("a page to view and to print", 1, false);
    let render = |document: &Document, usage| {
        let options = RenderOptions {
            usage,
            ..RenderOptions::default()
        };
        document.page(0).expect("the page").render(&options)
    };
    let layered = Carrier::Content {
        placement: StampPlacement::Under,
        layer: Some("For the printer".to_owned()),
    };
    for carrier in [over(), under(), layered, Carrier::Annotation] {
        for (occasion, viewed, printed) in [
            (Occasion::Always, true, true),
            (Occasion::Viewed, true, false),
            (Occasion::Printed, false, true),
        ] {
            let mark = Watermark {
                carrier: carrier.clone(),
                occasion,
                scale: Scale::Times(4.0),
                at: [0.0, 1.0],
                ..Watermark::new(DATE)
            };
            let mut editor = plain.editor();
            let source = WatermarkSource::Image(&IMAGE);
            mark.add(&mut editor, source).expect("it is drawn");
            for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
                let made = saved("the page marked", &plain, &editor, mode);
                for (usage, seen) in [
                    (Some(Usage::View), viewed),
                    (Some(Usage::Print), printed),
                    // One that is for no occasion is what a screen shows.
                    (None, viewed),
                ] {
                    let what = format!("{carrier:?} {occasion:?} for {usage:?}");
                    let (found, without) = (render(&made, usage), render(&plain, usage));
                    if seen {
                        assert!(apart(&found, &without) > 40, "{what} is not seen");
                    } else {
                        same_picture(found, without, &what);
                    }
                }
            }
        }
    }
}
