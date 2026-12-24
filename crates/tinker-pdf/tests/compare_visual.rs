//! Two pages compared by their pictures ([`Page::compare_visually`]): where they differ, held to
//! pages of areas that the test puts on its own grid.

#[path = "written_support/mod.rs"]
mod written_support;

use tinker_pdf::{
    page_objects, Bitmap, CompareError, ComparedDocument, CompressedImage, DeviceSpace, Document,
    DocumentBuilder, DocumentError, ExtGState, FormXObject, Function, IgnoredRegion,
    ImageColorSpace, ImageData, OverlayColours, Page, PixelFormat, PixelRegion, RenderOptions,
    Shading, ShadingPattern, SoftMask, TilingPattern, TilingType, TransparencyGroup,
    VisualComparison, VisualObject, VisualObjectChange, VisualObjectKind, VisualObjectPlace,
    VisualOptions, VisualPair, VisualRegion, VisualSide, WriteOptions,
};

/// Four sides: the left one, the bottom, the right one and the top.
type Sides = (f64, f64, f64, f64);

/// An area of one colour.
type Area = (Sides, [u8; 3]);

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREY: [u8; 3] = [128, 128, 128];

/// How a page lies: its crop box in a media box that is larger all round, and its `/Rotate`.
#[derive(Clone, Copy, Debug)]
struct Lies {
    crop: Sides,
    turned: i64,
}

const UPRIGHT: Lies = Lies {
    crop: (0.0, 0.0, 300.0, 400.0),
    turned: 0,
};

/// A committed face, which the text of the pages is drawn with in every build.
const FACE: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

/// A document to put pages in that has that face embedded as `F1`.
fn with_face() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F1", b"LiberationSans", FACE));
    builder
}

/// A document of a page of text and a drawing with `areas` over them.
fn page_of(lies: Lies, areas: &[Area]) -> Page {
    let (x0, y0, x1, y1) = lies.crop;
    let mut builder = with_face();
    builder.add_page(x1 + 20.0, y1 + 20.0, |page| {
        page.set_media_box(x0 - 10.0, y0 - 10.0, x1 + 10.0, y1 + 10.0);
        page.set_crop_box(x0, y0, x1, y1);
        page.set_rotation(lies.turned);
        for line in 0..18 {
            let y = y1 - 30.0 - 20.0 * f64::from(line);
            page.text(
                b"F1",
                11.0,
                x0 + 20.0,
                y,
                "What is on both of the two pages",
            );
        }
        page.raw(b"0.3 0.7 0.5 RG 3 w 40 60 m 90 200 180 20 260 330 c S\n");
        for ((x0, y0, x1, y1), [r, g, b]) in areas {
            let colour = [r, g, b].map(|c| f64::from(*c) / 255.0);
            let fill = format!(
                "{} {} {} rg {x0} {y0} {} {} re f\n",
                colour[0],
                colour[1],
                colour[2],
                x1 - x0,
                y1 - y0
            );
            page.raw(fill.as_bytes());
        }
    });
    let document = written_support::authored("a page to compare", builder.finish());
    document.page(0).expect("the page")
}

/// The pixels of a picture at `scale` that `sides` of a page is, whichever way it lies.
fn pixels(lies: Lies, scale: f64, (x0, y0, x1, y1): Sides) -> PixelRegion {
    let (left, bottom, right, top) = lies.crop;
    let (x, y, width, height) = match lies.turned {
        0 => (x0 - left, top - y1, x1 - x0, y1 - y0),
        90 => (y0 - bottom, x0 - left, y1 - y0, x1 - x0),
        180 => (right - x1, y0 - bottom, x1 - x0, y1 - y0),
        _ => (top - y1, right - x1, y1 - y0, x1 - x0),
    };
    let whole = |points: f64| {
        let pixels = points * scale;
        assert_eq!(pixels.fract(), 0.0, "an area on whole pixels");
        pixels as u32
    };
    PixelRegion::new(whole(x), whole(y), whole(width), whole(height))
}

fn alike(a: Sides, b: Sides) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
}

/// Whether `region` is `sides` of both pages, which lie the same way, each of its pixels
/// another by `greatest` at most.
fn is_of(region: &VisualRegion, lies: Lies, scale: f64, sides: Sides, greatest: u8) -> bool {
    let pixels = pixels(lies, scale, sides);
    region.pixels == pixels
        && region.differing == u64::from(pixels.width) * u64::from(pixels.height)
        && region.greatest == greatest
        && alike(region.old, sides)
        && alike(region.new, sides)
}

/// **What two pages differ in is what is reported, and all of it.** The areas are put on the one
/// page, taken off it and painted another colour, on pages that lie every way and are drawn at
/// several scales; each is one region, its rectangle and no more, on either page. A page drawn
/// twice, and one of a file that was written again, differ in nothing.
#[test]
fn known_differences_are_the_regions_reported() {
    // On whole points of a grid of two, so that they are on whole pixels at one and a half.
    let there: Area = ((40.0, 300.0, 76.0, 330.0), RED);
    let painted: Sides = (140.0, 200.0, 200.0, 206.0);
    let gone: Area = ((210.0, 80.0, 212.0, 180.0), BLUE);
    let come: Area = ((236.0, 40.0, 262.0, 60.0), GREY);
    let lies = |crop: Sides, turned: i64| Lies { crop, turned };
    for (lies, scales) in [
        (UPRIGHT, &[1.0, 1.5, 2.0, 3.0][..]),
        (lies((20.0, 10.0, 280.0, 390.0), 90), &[1.5, 2.0]),
        (lies((20.0, 10.0, 280.0, 390.0), 180), &[1.0, 2.0]),
        (lies((-16.0, -20.0, 300.0, 380.0), 270), &[1.5, 2.0]),
    ] {
        let old = page_of(lies, &[there, (painted, RED), gone]);
        let new = page_of(lies, &[there, (painted, BLUE), come]);
        for scale in scales.iter().copied() {
            let mut options = VisualOptions::default();
            options.render.scale = scale;
            let found = old.compare_visually(&new, &options);
            let context = format!("{lies:?} at {scale}: {found:?}");
            assert_eq!((found.scale, found.gap), (scale, 4.0), "{context}");
            assert!(!found.is_same(), "{context}");
            // What came and what went is another than the paper and the line under it.
            let areas = [(painted, 255), (gone.0, 255), (come.0, 127)];
            for (sides, greatest) in areas {
                let is = |region: &&VisualRegion| is_of(region, lies, scale, sides, greatest);
                let count = found.regions.iter().filter(is).count();
                assert_eq!(count, 1, "{sides:?}, {context}");
            }
            assert_eq!(found.regions.len(), areas.len(), "{context}");
            let place = |region: &VisualRegion| (region.pixels.y, region.pixels.x);
            assert!(found
                .regions
                .windows(2)
                .all(|two| place(&two[0]) <= place(&two[1])));

            for page in [&old, &new] {
                let same = page.compare_visually(page, &options);
                assert!(same.is_same() && same.regions.is_empty(), "{same:?}");
            }
        }
    }

    // Pages of text, annotations and form fields, and the same written again.
    for name in [
        "annotations.pdf",
        "form-fields.pdf",
        "outline-3level.pdf",
        "versions/lease-1.pdf",
    ] {
        let path = format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"));
        let file = std::fs::read(path).expect("the fixture is there");
        let document = Document::open(file.clone()).expect("the fixture opens");
        let saved = document.editor().save(&WriteOptions::default());
        let written = written_support::rewritten("a fixture written again", &file, &saved);
        for index in 0..document.page_count() {
            let (old, new) = (document.page(index), written.page(index));
            let (old, new) = old.zip(new).expect("as many pages");
            let options = VisualOptions {
                threshold: 0,
                ..VisualOptions::default()
            };
            let same = old.compare_visually(&new, &options);
            assert!(same.is_same(), "{name}: {same:?}");
            assert_eq!((same.old.page, same.new.page), (index, index));
        }
    }
}

/// A page of paper with `areas` on it, 100 points wide and high.
fn paper(areas: &[Area]) -> Page {
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |page| {
        for ((x0, y0, x1, y1), colour) in areas {
            let [r, g, b] = colour.map(|c| f64::from(c) / 255.0);
            let (width, height) = (x1 - x0, y1 - y0);
            page.raw(format!("{r} {g} {b} rg {x0} {y0} {width} {height} re f\n").as_bytes());
        }
    });
    let document = written_support::authored("paper with areas", builder.finish());
    document.page(0).expect("the page")
}

/// A pixel is another where one of its colours is further off than the threshold, whichever it
/// is, and not where it is as far.
#[test]
fn a_difference_is_one_above_the_threshold() {
    let area = (20.0, 20.0, 40.0, 40.0);
    let old = paper(&[(area, [100, 100, 100])]);
    for (colour, by) in [
        ([100, 100, 100], 0),
        ([101, 100, 100], 1),
        ([100, 92, 100], 8),
        ([100, 100, 109], 9),
        ([130, 60, 95], 40),
    ] {
        let new = paper(&[(area, colour)]);
        for threshold in [0, 7, 8, 9, 39, 40, 255] {
            let options = VisualOptions {
                threshold,
                ..VisualOptions::default()
            };
            let found = old.compare_visually(&new, &options);
            let greatest: Vec<u8> = found.regions.iter().map(|region| region.greatest).collect();
            let expected: &[u8] = if by > threshold { &[by] } else { &[] };
            assert_eq!(greatest, expected, "{colour:?} above {threshold}");
        }
    }
}

/// Differences as far apart as the gap, across, down or both, are one region, and further apart
/// they are two; those between which others lie hang together through them.
#[test]
fn differences_near_each_other_are_one_region() {
    let square = |x: f64, y: f64| ((x, y, x + 4.0, y + 4.0), RED);
    let none = paper(&[]);
    let count = |areas: &[Area], gap: f64| {
        let options = VisualOptions {
            gap,
            ..VisualOptions::default()
        };
        let found = none.compare_visually(&paper(areas), &options);
        assert_eq!(found.gap, gap.max(0.0));
        found.regions.len()
    };
    // Two squares with 6 points between them, one way, the other and both.
    for other in [square(20.0, 10.0), square(10.0, 20.0), square(20.0, 20.0)] {
        let two = [square(10.0, 10.0), other];
        assert_eq!(
            [0.0, 5.5, 6.0, 40.0].map(|gap| count(&two, gap)),
            [2, 2, 1, 1]
        );
    }
    let row = [10.0, 20.0, 30.0, 40.0].map(|x| square(x, 10.0));
    assert_eq!([5.5, 6.0].map(|gap| count(&row, gap)), [4, 1]);
    // Two that touch by a corner are one however small the gap is, or whatever it is.
    let corner = [square(10.0, 10.0), square(14.0, 14.0)];
    assert_eq!(count(&corner, 0.0), 1);
    assert_eq!(count(&corner, -3.0), 1);
}

/// Two pictures that differ in more specks than are reported have fewer and larger regions, all
/// of the specks in them, and say how far those reach.
#[test]
fn a_page_of_specks_has_fewer_and_larger_regions() {
    let mut builder = DocumentBuilder::new();
    // 80 by 80 squares of a pixel, each two from the next.
    builder.add_page(240.0, 240.0, |page| {
        for at in 0..6400 {
            let (x, y) = (3 * (at % 80), 3 * (at / 80));
            page.raw(format!("{x} {y} 1 1 re f\n").as_bytes());
        }
    });
    let specks = written_support::authored("specks", builder.finish());
    let mut builder = DocumentBuilder::new();
    builder.add_page(240.0, 240.0, |_| {});
    let none = written_support::authored("no specks", builder.finish());
    let options = VisualOptions {
        render: RenderOptions::default(),
        gap: 0.0,
        ..VisualOptions::default()
    };
    let (specks, none) = (
        specks.page(0).expect("a page"),
        none.page(0).expect("a page"),
    );
    let found = specks.compare_visually(&none, &options);
    let [region] = &found.regions[..] else {
        panic!("{} regions", found.regions.len());
    };
    assert_eq!((region.differing, found.gap), (6400, 3.0));
    assert_eq!(region.pixels, PixelRegion::new(0, 2, 238, 238));
}

/// Pages of two sizes lie with their upper left corners together, past the sides of a page
/// there is paper, and the sizes alone are a difference: what only the larger page has room for
/// is a region where it is not paper.
#[test]
fn pages_of_two_sizes_lie_corner_to_corner() {
    let sheet = |width: f64, height: f64, down: &[(f64, f64)]| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(width, height, |page| {
            for (x, down) in down {
                let y = height - down - 10.0;
                page.raw(format!("1 0 0 rg {x} {y} 10 10 re f\n").as_bytes());
            }
        });
        let document = written_support::authored("a sheet", builder.finish());
        document.page(0).expect("the page")
    };
    let old = sheet(100.0, 60.0, &[(20.0, 20.0)]);
    let new = sheet(80.0, 90.0, &[(20.0, 20.0)]);
    let options = VisualOptions::default();
    let found = old.compare_visually(&new, &options);
    assert!(found.regions.is_empty(), "{found:?}");
    assert!(!found.is_same());
    let size = |side: &VisualSide| (side.width, side.height);
    assert_eq!(
        (size(&found.old), size(&found.new)),
        ((200, 120), (160, 180))
    );

    // On the old page to the right of where the new one ends, and on the new one below where
    // the old one does.
    let old = sheet(100.0, 60.0, &[(20.0, 20.0), (85.0, 5.0)]);
    let new = sheet(80.0, 90.0, &[(20.0, 20.0), (30.0, 70.0)]);
    let found = old.compare_visually(&new, &options);
    let regions = found.regions.iter().map(|r| (r.pixels, r.old, r.new));
    let expected = [
        (
            PixelRegion::new(170, 10, 20, 20),
            (85.0, 45.0, 95.0, 55.0),
            (85.0, 75.0, 95.0, 85.0),
        ),
        (
            PixelRegion::new(60, 140, 20, 20),
            (30.0, -20.0, 40.0, -10.0),
            (30.0, 10.0, 40.0, 20.0),
        ),
    ];
    assert_eq!(regions.collect::<Vec<_>>(), expected);
}

/// Pages are compared as they look on paper, whatever kind of bitmap the options ask for, and
/// both at the scale that the larger of them can be drawn at.
#[test]
fn pages_are_drawn_whole_and_alike() {
    let area = |colour| ((20.0, 20.0, 40.0, 40.0), colour);
    let (old, new) = (paper(&[area(RED)]), paper(&[area(BLUE)]));
    let plain = VisualOptions::default();
    let mut other = plain.clone();
    other.render = RenderOptions {
        format: PixelFormat::CmykA8,
        allow_cmyk: true,
        region: Some(PixelRegion::new(0, 0, 3, 3)),
        transparent: true,
        premultiplied: true,
        ..plain.render.clone()
    };
    let found = old.compare_visually(&new, &plain);
    assert_eq!(found.regions.len(), 1);
    assert_eq!(old.compare_visually(&new, &other), found);
    other.render.scale = f64::NAN;
    assert_eq!(old.compare_visually(&new, &other).scale, 1.0);

    // Each of the two has few pixels, and what is as wide as the one and as high as the other has
    // more than are drawn: both are drawn at less. They are black past their sides too, so that
    // no pixel is in part.
    let strip = |width: f64, height: f64| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(width, height, |page| page.raw(b"0 -9 14000 14009 re f"));
        let document = written_support::authored("a strip", builder.finish());
        document.page(0).expect("the page")
    };
    let mut options = VisualOptions::default();
    options.render.scale = 3.0;
    let (wide, high) = (strip(14000.0, 10.0), strip(10.0, 14000.0));
    let found = wide.compare_visually(&high, &options);
    assert!(found.scale > 0.58 && found.scale < 0.59, "{}", found.scale);
    let pixels = |points: f64| (points * found.scale).ceil() as u32;
    let size = |side: &VisualSide| (side.width, side.height);
    assert_eq!(size(&found.old), (pixels(14000.0), pixels(10.0)));
    assert_eq!(size(&found.new), (pixels(10.0), pixels(14000.0)));
    // All of either is another but what is in the corner that both have.
    let (long, short) = (u64::from(pixels(14000.0)), u64::from(pixels(10.0)));
    let [region] = &found.regions[..] else {
        panic!("{} regions", found.regions.len());
    };
    assert_eq!(region.differing, 2 * long * short - 2 * short * short);
}

/// The picture of a comparison as `docs/features/rendering.md` has it, made here from the two
/// renders: `ignored` are the pixels that are left out.
fn overlay_of(
    [old, new]: [&Bitmap; 2],
    options: &VisualOptions,
    ignored: &[PixelRegion],
) -> Vec<u8> {
    let pixel = |picture: &Bitmap, x: u32, y: u32| {
        if x >= picture.width || y >= picture.height {
            return [255; 3];
        }
        let at = y as usize * picture.stride + 3 * x as usize;
        [0, 1, 2].map(|channel| picture.data[at + channel])
    };
    let mut overlay = Vec::new();
    for y in 0..old.height.max(new.height) {
        for x in 0..old.width.max(new.width) {
            let (a, b) = (pixel(old, x, y), pixel(new, x, y));
            let by = (0..3).map(|channel| a[channel].abs_diff(b[channel]));
            let differs = by.max().expect("three") > options.threshold;
            let is_there = |pixel: [u8; 3]| pixel.iter().any(|c| 255 - c > options.threshold);
            let grey = {
                let [r, g, b] = b.map(u32::from);
                ((3 * 255 + (299 * r + 587 * g + 114 * b + 500) / 1000) / 4) as u8
            };
            let is_ignored = ignored.iter().any(|region| {
                let across = region.x..region.x + region.width;
                let down = region.y..region.y + region.height;
                across.contains(&x) && down.contains(&y)
            });
            overlay.extend(if is_ignored {
                [grey - grey / 8, grey - grey / 8, grey]
            } else if !differs {
                [grey; 3]
            } else if !is_there(b) {
                options.colours.old
            } else if !is_there(a) {
                options.colours.new
            } else {
                options.colours.both
            });
        }
    }
    overlay
}

/// **What is ignored is never reported, and the picture shows the rest.** Changes in the areas
/// that are left out are no regions, a change that is partly in one is the rest of it, and every
/// pixel of the picture is the one made here from the two renders: over pages that lie every
/// way, with colours of the default and others.
#[test]
fn ignored_regions_and_the_overlay() {
    let painted: Sides = (140.0, 200.0, 200.0, 206.0);
    let gone: Area = ((210.0, 80.0, 212.0, 180.0), BLUE);
    let come: Area = ((236.0, 40.0, 262.0, 60.0), GREY);
    let own = OverlayColours {
        old: [1, 2, 3],
        new: [40, 50, 60],
        both: [200, 100, 0],
    };
    for (turned, scale, colours) in [
        (0, 1.5, OverlayColours::default()),
        (90, 1.0, own),
        (180, 2.0, OverlayColours::default()),
        (270, 1.5, own),
    ] {
        let lies = Lies {
            crop: (20.0, 10.0, 280.0, 390.0),
            turned,
        };
        let old = page_of(lies, &[(painted, RED), gone]);
        let new = page_of(lies, &[(painted, BLUE), come]);
        let mut options = VisualOptions {
            colours,
            ..VisualOptions::default()
        };
        options.render.scale = scale;
        let renders = [&old, &new].map(|page| page.render(&options.render));
        let renders = [&renders[0], &renders[1]];

        let (found, overlay) = old.compare_overlaid(&new, &options);
        assert_eq!(found, old.compare_visually(&new, &options));
        assert_eq!(found.regions.len(), 3);
        assert_eq!(
            (overlay.width, overlay.height),
            (renders[0].width, renders[0].height)
        );
        assert_eq!(overlay.format, PixelFormat::Rgb8);
        assert!(
            overlay.data == overlay_of(renders, &options, &[]),
            "{lies:?}"
        );
        // What each of the three is drawn in: what went, what came, and what is another.
        for (sides, colour) in [
            (gone.0, colours.old),
            (come.0, colours.new),
            (painted, colours.both),
        ] {
            let PixelRegion { x, y, .. } = pixels(lies, scale, sides);
            let at = y as usize * overlay.stride + 3 * x as usize;
            assert_eq!(overlay.data[at..at + 3], colour, "{sides:?} of {lies:?}");
        }

        // One left out on every page, one on this page, and of the third the left half, whose
        // corners are given the other way round. One on another page is not left out.
        let half = (140.0, 200.0, 170.0, 206.0);
        let left_out = |page: Option<u32>, rect: Sides| IgnoredRegion { page, rect };
        options.ignored = vec![
            left_out(None, gone.0),
            left_out(Some(0), come.0),
            left_out(None, (half.2, half.3, half.0, half.1)),
            left_out(Some(1), painted),
        ];
        let (found, overlay) = old.compare_overlaid(&new, &options);
        assert_eq!(found, old.compare_visually(&new, &options));
        let [rest] = &found.regions[..] else {
            panic!("{found:?}");
        };
        assert!(is_of(rest, lies, scale, (170.0, 200.0, 200.0, 206.0), 255));
        let areas = [gone.0, come.0, half].map(|sides| pixels(lies, scale, sides));
        assert!(
            overlay.data == overlay_of(renders, &options, &areas),
            "{lies:?}"
        );

        options.ignored.push(left_out(None, painted));
        assert!(old.compare_visually(&new, &options).is_same());
    }

    // A page of another size beside it, and what is left out past the sides of the old one.
    let sheet = |width: f64, height: f64| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(width, height, |page| {
            page.raw(format!("0 0 {width} {height} re f\n").as_bytes());
        });
        let document = written_support::authored("a black sheet", builder.finish());
        document.page(0).expect("the page")
    };
    let (old, new) = (sheet(60.0, 40.0), sheet(50.0, 70.0));
    let options = VisualOptions {
        ignored: vec![IgnoredRegion {
            page: None,
            rect: (f64::NEG_INFINITY, -10.0, 20.0, -1000.0),
        }],
        ..VisualOptions::default()
    };
    let (found, overlay) = old.compare_overlaid(&new, &options);
    assert_eq!((overlay.width, overlay.height), (120, 140));
    let renders = [&old, &new].map(|page| page.render(&options.render));
    let area = PixelRegion::new(0, 100, 40, 40);
    let expected = overlay_of([&renders[0], &renders[1]], &options, &[area]);
    assert!(overlay.data == expected);
    // To the right of the new sheet the old one alone is black, and below the old one the new
    // one alone, but for what is left out of it.
    let [region] = &found.regions[..] else {
        panic!("{found:?}");
    };
    assert_eq!(region.differing, 20 * 80 + 100 * 60 - 40 * 40);
}

/// A change is left out by the rectangle round it wherever its sides fall among the pixels, and
/// is there again where the rectangle does not reach round it.
#[test]
fn a_change_in_an_ignored_region_is_none() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |below: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 100_000) as f64 / 100_000.0 * below
    };
    let old = paper(&[]);
    for _ in 0..60 {
        let (x, y) = (5.0 + next(40.0), 5.0 + next(40.0));
        let (width, height) = (4.0 + next(40.0), 4.0 + next(40.0));
        let area = (x, y, x + width, y + height);
        let new = paper(&[(area, RED)]);
        let mut options = VisualOptions::default();
        options.render.scale = 1.0 + next(3.0);
        let mut ignore = |rect: Sides| {
            options.ignored = vec![IgnoredRegion { page: None, rect }];
            old.compare_visually(&new, &options)
        };
        let found = ignore(area);
        assert!(found.is_same(), "{area:?}: {found:?}");
        let short = (x, y, x + width - 2.0, y + height);
        assert_eq!(ignore(short).regions.len(), 1, "{area:?}");
    }
}

/// `by` to the right and down as a page that is turned so is shown, in the page's own space.
fn in_its_space(turned: i64, by: (f64, f64)) -> (f64, f64) {
    match turned {
        0 => (by.0, -by.1),
        90 => (by.1, by.0),
        180 => (-by.0, by.1),
        _ => (-by.1, -by.0),
    }
}

/// A page of `width` by `height` points with text, lines, a curve and an area of colour on it, and
/// `areas`: all of it `by` further to the right and down than where the test has it.
fn moved_page((width, height): (f64, f64), turned: i64, by: (f64, f64), areas: &[Area]) -> Page {
    let mut builder = with_face();
    builder.add_page(width, height, |page| {
        page.set_rotation(turned);
        let (x, y) = in_its_space(turned, by);
        page.raw(format!("1 0 0 1 {x} {y} cm\n").as_bytes());
        for line in 0..14 {
            let y = 250.0 - 14.0 * f64::from(line);
            page.text(
                b"F1",
                10.0,
                50.0,
                y,
                "A line of what both of the pages have on them",
            );
        }
        page.raw(b"0.2 0.4 0.7 rg 60 268 80 9 re f 0 G 0.7 w 50 40 m 230 40 l S\n");
        page.raw(b"0.3 0.7 0.5 RG 3 w 40 60 m 90 200 180 20 240 240 c S\n");
        for ((x0, y0, x1, y1), colour) in areas {
            let [r, g, b] = colour.map(|c| f64::from(c) / 255.0);
            let (width, height) = (x1 - x0, y1 - y0);
            page.raw(format!("{r} {g} {b} rg {x0} {y0} {width} {height} re f\n").as_bytes());
        }
    });
    let document = written_support::authored("a page further on", builder.finish());
    document.page(0).expect("the page")
}

/// How to compare pages at `scale` that may be `align` points further on.
fn aligned(scale: f64, align: f64) -> VisualOptions {
    let mut options = VisualOptions {
        align,
        ..VisualOptions::default()
    };
    options.render.scale = scale;
    options
}

/// Whether `found` is `by` to a thirty-second of a pixel, half as far as a glyph is moved at least
/// where it is moved at all.
fn is_near(scale: f64, found: (f64, f64), by: (f64, f64)) -> bool {
    let near = |found: f64, by: f64| (found - by).abs() * scale < 1.0 / 32.0;
    near(found.0, by.0) && near(found.1, by.1)
}

/// **A page that is only further on differs in nothing, and one that is further on and has a change
/// differs in that alone.** By whole points and by parts of a pixel, to every side, on pages that
/// lie every way.
#[test]
fn shifted_pages_align() {
    let size = (280.0, 300.0);
    let changed: Area = ((150.0, 20.0, 180.0, 32.0), RED);
    for (turned, by, scale) in [
        (0, (3.0, 2.0), 1.0),
        (0, (-12.0, 7.5), 2.0),
        (0, (0.21, -0.4), 2.0),
        (0, (3.7, -2.3), 1.0),
        (0, (-10.334, -20.777), 1.5),
        (0, (0.0, 14.0), 1.0),
        (90, (4.4, 9.1), 1.5),
        (180, (-6.25, 3.3), 1.0),
        (270, (17.9, -0.55), 1.0),
    ] {
        let context = format!("{by:?} at {scale}, turned by {turned}");
        let old = moved_page(size, turned, (0.0, 0.0), &[]);
        let new = moved_page(size, turned, by, &[]);
        let options = aligned(scale, 30.0);
        assert!(!old.compare_visually(&new, &aligned(scale, 0.0)).is_same());
        let found = old.compare_visually(&new, &options);
        assert!(found.is_same(), "{context}: {found:?}");
        assert!(
            is_near(scale, found.shift, by),
            "{context}: {:?}",
            found.shift
        );

        // A change that is of whole pixels where the old page has it. What the shift is found
        // off by, where it is none of whole pixels, shows as another row of them at most on each
        // side.
        let new = moved_page(size, turned, by, &[changed]);
        let (found, overlay) = old.compare_overlaid(&new, &options);
        let [region] = &found.regions[..] else {
            panic!("{context}: {:?}", found.regions);
        };
        assert!(
            is_near(scale, found.shift, by),
            "{context}: {:?}",
            found.shift
        );
        let lies = Lies {
            crop: (0.0, 0.0, size.0, size.1),
            turned,
        };
        let expected = pixels(lies, scale, changed.0);
        let is_whole = [by.0, by.1].iter().all(|by| (by * scale).fract() == 0.0);
        let more = if is_whole { 0 } else { 2 };
        let count =
            |more: u32| u64::from(expected.width + more) * u64::from(expected.height + more);
        let differing = region.differing;
        assert!(
            (count(0)..=count(more)).contains(&differing),
            "{context}: {region:?}"
        );
        let off = (f64::from(more) / 2.0 + 1.0 / 32.0) / scale;
        let is_round = |sides: Sides, by: (f64, f64)| {
            let near = |found: f64, side: f64| (found - side).abs() < off;
            let ((x0, y0, x1, y1), (x, y)) = (changed.0, by);
            near(sides.0, x0 + x)
                && near(sides.1, y0 + y)
                && near(sides.2, x1 + x)
                && near(sides.3, y1 + y)
        };
        assert!(is_round(region.old, (0.0, 0.0)), "{context}: {region:?}");
        assert!(
            is_round(region.new, in_its_space(turned, by)),
            "{context}: {region:?}"
        );

        // The picture is of the two as they were laid on each other, and has the change where the
        // region is.
        let whole = |by: f64| (by * scale).floor().abs() as u32;
        let picture = old.render(&options.render);
        let together = (picture.width + whole(by.0), picture.height + whole(by.1));
        assert_eq!((overlay.width, overlay.height), together, "{context}");
        let PixelRegion { x, y, .. } = region.pixels;
        let at = y as usize * overlay.stride + 3 * x as usize;
        assert_eq!(overlay.data[at..at + 3], options.colours.new, "{context}");
    }
}

/// Pages of two sizes whose content is further on, a page that is one picture, and one that is not
/// further on at all but has a change.
#[test]
fn a_shift_is_found_on_pages_of_every_kind() {
    // What is in the middle of both sheets, the one of which has 40 points more over it.
    let old = moved_page((280.0, 300.0), 0, (0.0, 0.0), &[]);
    let new = moved_page((300.0, 340.0), 0, (10.3, 21.9 - 40.0), &[]);
    let found = old.compare_visually(&new, &aligned(1.0, 30.0));
    assert!(found.regions.is_empty() && !found.is_same(), "{found:?}");
    assert!(is_near(1.0, found.shift, (10.3, 21.9)), "{:?}", found.shift);

    // A scan: a picture of 160 by 120 samples of every grey, each as large as a pixel.
    let scan = |x: f64, y: f64, spot: bool| {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let sample = |at: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let is_spot = (40..50).contains(&(at % 160)) && (70..80).contains(&(at / 160));
            match spot && is_spot {
                true => 255,
                false => (seed % 200) as u8,
            }
        };
        let samples: Vec<u8> = (0..160 * 120).map(sample).collect();
        let mut builder = DocumentBuilder::new();
        let image = ImageData::Gray8 {
            width: 160,
            height: 120,
            data: &samples,
        };
        assert!(builder.add_image(b"Scan", &image));
        builder.add_page(120.0, 100.0, |page| page.image(b"Scan", x, y, 80.0, 60.0));
        let document = written_support::authored("a scan", builder.finish());
        document.page(0).expect("the page")
    };
    let old = scan(20.0, 20.0, false);
    for (x, y) in [(23.0, 14.5), (17.3, 22.2)] {
        let by = (x - 20.0, 20.0 - y);
        let found = old.compare_visually(&scan(x, y, false), &aligned(2.0, 12.0));
        assert!(found.is_same(), "{by:?}: {found:?}");
        assert!(is_near(2.0, found.shift, by), "{by:?}: {:?}", found.shift);
        let found = old.compare_visually(&scan(x, y, true), &aligned(2.0, 12.0));
        let [region] = &found.regions[..] else {
            panic!("{by:?}: {:?}", found.regions);
        };
        // The spot is from the 40th sample and the 70th row on, of half a point each.
        let spot = (40.0, 40.0, 45.0, 45.0);
        assert!(alike(region.old, spot), "{by:?}: {region:?}");
    }

    // Not further on, whatever changed: laid corner to corner, and what changed is all there is.
    let changed: Area = ((150.0, 20.0, 180.0, 32.0), BLUE);
    let old = moved_page((280.0, 300.0), 0, (0.0, 0.0), &[]);
    let new = moved_page((280.0, 300.0), 0, (0.0, 0.0), &[changed]);
    let found = old.compare_visually(&new, &aligned(2.0, 30.0));
    assert_eq!((found.shift, found.regions.len()), ((0.0, 0.0), 1));
    assert_eq!(
        found.regions,
        old.compare_visually(&new, &aligned(2.0, 0.0)).regions
    );

    // Further on than was asked for: the pages are laid no further off than that.
    let new = moved_page((280.0, 300.0), 0, (20.0, 0.0), &[]);
    for align in [4.0, -30.0, f64::NAN] {
        let found = old.compare_visually(&new, &aligned(1.0, align));
        assert!(
            !found.is_same() && found.shift.0.abs() <= 4.0,
            "{align}: {found:?}"
        );
    }
}

/// Something a test has a page draw.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Thing {
    /// A filled rectangle, so wide and so high.
    Area(f64, f64),
    /// A line of two points' width, so far to the right and up.
    Line(f64, f64),
    /// A bow with a triangle in it, 40 points wide and 30 high.
    Bow,
    /// A picture made from this number, 30 points wide and 20 high.
    Image(u8),
    /// Text, ten points high and six wide a letter.
    Text(&'static str),
}

/// A thing, the lower left corner of the box of what there is to see of it, and its colour.
type Drawn = (Thing, (f64, f64), [u8; 3]);

const BLACK: [u8; 3] = [0, 0, 0];

/// The box of what there is to see of a thing.
fn box_of((thing, (x, y), _): &Drawn) -> Sides {
    let (width, height) = match thing {
        Thing::Area(width, height) => (*width, *height),
        Thing::Line(across, up) => (across + 2.0, up + 2.0),
        Thing::Bow => (40.0, 30.0),
        Thing::Image(_) => (30.0, 20.0),
        Thing::Text(text) => (6.0 * text.chars().count() as f64, 10.0),
    };
    (*x, *y, x + width, y + height)
}

/// The operators that draw a thing, its text in the font `F1`.
fn operators((thing, (x, y), colour): &Drawn) -> String {
    let [r, g, b] = colour.map(|c| f64::from(c) / 255.0);
    let colour = format!("{r} {g} {b} rg {r} {g} {b} RG");
    match thing {
        Thing::Area(width, height) => format!("{colour} {x} {y} {width} {height} re f\n"),
        Thing::Line(across, up) => {
            let (x, y) = (x + 1.0, y + 1.0);
            format!("{colour} 2 w {x} {y} m {} {} l S\n", x + across, y + up)
        }
        Thing::Bow => format!(
            "{colour} q 1 0 0 1 {x} {y} cm 0 0 m 0 30 40 30 40 0 c h 12 4 m 28 4 l 20 16 l h f* Q\n"
        ),
        Thing::Image(seed) => format!("q 30 0 0 20 {x} {y} cm /Im{seed} Do Q\n"),
        Thing::Text(text) => format!("{colour} BT /F1 10 Tf {x} {} Td ({text}) Tj ET\n", y + 2.0),
    }
}

/// A picture of eight by eight samples.
fn samples(seed: u8) -> Vec<u8> {
    (0..64u8)
        .map(|at| at.wrapping_mul(seed).wrapping_mul(29))
        .collect()
}

/// A document of one page that lies so and draws what `content` says, with the images of the
/// numbers up to 5 and a font of letters of one width.
fn drawn_as(lies: Lies, content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Courier");
    for seed in 1..=5 {
        let name = format!("Im{seed}");
        let image = ImageData::Gray8 {
            width: 8,
            height: 8,
            data: &samples(seed),
        };
        assert!(builder.add_image(name.as_bytes(), &image));
    }
    let (x0, y0, x1, y1) = lies.crop;
    builder.add_page(x1 + 20.0, y1 + 20.0, |page| {
        page.set_media_box(x0 - 10.0, y0 - 10.0, x1 + 10.0, y1 + 10.0);
        page.set_crop_box(x0, y0, x1, y1);
        page.set_rotation(lies.turned);
        page.raw(content.as_bytes());
    });
    written_support::authored("a page of things", builder.finish())
}

/// The first page of a document.
fn first(document: &Document) -> Page {
    document.page(0).expect("the page")
}

/// What became of a thing, and where the old page and the new one have it.
type Became = (
    VisualObjectKind,
    VisualObjectChange,
    Option<Sides>,
    Option<Sides>,
);

fn kind_of((thing, ..): &Drawn) -> VisualObjectKind {
    match thing {
        Thing::Text(text) => VisualObjectKind::Text((*text).to_string()),
        Thing::Image(_) => VisualObjectKind::Image,
        _ => VisualObjectKind::Path,
    }
}

/// What two pages draw that is not the same on both.
fn changes(old: &Document, new: &Document, options: &VisualOptions) -> Vec<VisualObject> {
    let (old, new) = (&first(old), &first(new));
    let options = VisualOptions {
        objects: true,
        ..options.clone()
    };
    let found = old.compare_visually(new, &options);
    let is_same = found.regions.is_empty() && old.size() == new.size();
    let objects = found.objects.clone().expect("the objects were asked for");
    assert_eq!(found.is_same(), is_same && objects.changes.is_empty());
    assert_eq!(objects.unread, 0);
    // Beside them the pictures are compared as they are without.
    let without = VisualOptions {
        objects: false,
        ..options
    };
    let without = old.compare_visually(new, &without);
    assert_eq!((without.regions, without.objects), (found.regions, None));
    objects.changes
}

/// Holds `found` to be `expected`, in whichever order.
fn hold(found: &[VisualObject], expected: &[Became], context: &str) {
    let is = |found: &VisualObject, (kind, change, old, new): &Became| {
        let at =
            |found: &Option<VisualObjectPlace>, expected: &Option<Sides>| match (found, expected) {
                (Some(found), Some(expected)) => alike(found.rect, *expected),
                (found, expected) => found.is_none() && expected.is_none(),
            };
        found.kind == *kind && found.change == *change && at(&found.old, old) && at(&found.new, new)
    };
    for one in expected {
        let count = found.iter().filter(|found| is(found, one)).count();
        assert_eq!(count, 1, "{context}: {one:?} in {found:#?}");
    }
    assert_eq!(found.len(), expected.len(), "{context}: {found:#?}");
}

/// **The things that one page draws and the other does not are what is reported, and where they
/// are.** Paths, images and runs of text are put on a page, taken off it and moved, on pages that
/// lie every way; what stays where it was is not reported, and neither is anything of two pages
/// that draw the same.
#[test]
fn vector_changes_are_found() {
    use VisualObjectChange::{Added, Moved, Removed};
    let stays: Vec<Drawn> = vec![
        (
            Thing::Text("What is on both of the pages"),
            (40.0, 340.0),
            BLACK,
        ),
        (Thing::Area(60.0, 4.0), (40.0, 330.0), RED),
        (Thing::Bow, (200.0, 330.0), GREY),
        (Thing::Image(1), (40.0, 300.0), BLACK),
        (Thing::Line(120.0, 0.0), (90.0, 310.0), BLUE),
        (Thing::Text("and stays there"), (40.0, 280.0), BLUE),
    ];
    let gone: Vec<Drawn> = vec![
        (Thing::Area(20.0, 12.0), (230.0, 290.0), RED),
        (Thing::Bow, (40.0, 240.0), BLUE),
        (Thing::Image(2), (100.0, 250.0), BLACK),
        (
            Thing::Text("only the old page says so"),
            (40.0, 220.0),
            BLACK,
        ),
        (Thing::Line(0.0, 50.0), (250.0, 220.0), GREY),
    ];
    let come: Vec<Drawn> = vec![
        (Thing::Area(20.0, 13.0), (150.0, 250.0), RED),
        (Thing::Line(30.0, 30.0), (200.0, 230.0), BLUE),
        (Thing::Image(3), (40.0, 190.0), BLACK),
        (
            Thing::Text("and only the new one this"),
            (80.0, 195.0),
            BLACK,
        ),
    ];
    // Each by another way.
    let moved: Vec<(Drawn, (f64, f64))> = vec![
        ((Thing::Area(33.0, 9.0), (40.0, 170.0), GREY), (43.0, 170.0)),
        ((Thing::Bow, (90.0, 150.0), RED), (150.0, 60.0)),
        ((Thing::Image(4), (150.0, 160.0), BLACK), (30.0, 30.0)),
        (
            (Thing::Text("the same text elsewhere"), (40.0, 130.0), RED),
            (81.0, 101.5),
        ),
        (
            (Thing::Line(25.0, 14.0), (220.0, 120.0), BLACK),
            (220.0, 140.0),
        ),
    ];
    let lies = |crop: Sides, turned: i64| Lies { crop, turned };
    for lies in [
        UPRIGHT,
        lies((20.0, 10.0, 290.0, 390.0), 90),
        lies((20.0, 10.0, 290.0, 390.0), 180),
        lies((-16.0, -20.0, 300.0, 380.0), 270),
    ] {
        let from = moved.iter().map(|(drawn, _)| *drawn);
        let old = stays.iter().copied().chain(gone.clone()).chain(from);
        let to = moved
            .iter()
            .map(|((thing, _, colour), to)| (*thing, *to, *colour));
        let to: Vec<Drawn> = to.collect();
        // Drawn in another order.
        let new = to.iter().copied().chain(come.clone()).chain(stays.clone());
        let content = |things: &[Drawn]| things.iter().map(operators).collect::<String>();
        let old = drawn_as(lies, &content(&old.collect::<Vec<_>>()));
        let new = drawn_as(lies, &content(&new.collect::<Vec<_>>()));

        let mut expected: Vec<Became> = Vec::new();
        for drawn in &gone {
            expected.push((kind_of(drawn), Removed, Some(box_of(drawn)), None));
        }
        for drawn in &come {
            expected.push((kind_of(drawn), Added, None, Some(box_of(drawn))));
        }
        for ((from, _), to) in moved.iter().zip(&to) {
            expected.push((kind_of(from), Moved, Some(box_of(from)), Some(box_of(to))));
        }
        let found = changes(&old, &new, &VisualOptions::default());
        hold(&found, &expected, &format!("{lies:?}"));
        // Each names the object that draws it.
        for (document, is_new) in [(&old, false), (&new, true)] {
            let read = page_objects::read(&document.editor(), 0).expect("the page reads");
            for found in &found {
                let place = if is_new { &found.new } else { &found.old };
                let Some(place) = place else {
                    continue;
                };
                let object = read.object(&place.object).expect("the object is there");
                assert!(alike(object.visible.expect("it shows"), place.rect));
            }
            assert_eq!(changes(document, document, &VisualOptions::default()), []);
        }
    }
}

/// A form that draws `content` and brings no resources.
fn form(content: &[u8], group: Option<TransparencyGroup>) -> FormXObject<'_> {
    FormXObject {
        bbox: [0.0, 0.0, 300.0, 400.0],
        matrix: None,
        group,
        content,
    }
}

/// **How a page is written is nothing to see.** A line shown in one string and in three, paths
/// drawn one by one and in one, what is drawn by a form and what is not, other names, an image
/// stored in another way and numbers rounded in another way: nothing of it is a change.
#[test]
fn what_is_only_written_otherwise_is_no_change() {
    let page = |builder: &mut DocumentBuilder, content: &[u8]| {
        builder.add_page(300.0, 400.0, |page| page.raw(content));
    };
    let gradient = |from: f64| Shading::Axial {
        color_space: DeviceSpace::Rgb,
        coords: [100.0, 0.0, 200.0, 0.0],
        function: Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![from, 0.0, 0.0],
            c1: vec![0.0, 0.0, 1.0],
            n: 1.0,
        },
        extend: (true, true),
    };
    let image = |width: u32| ImageData::Gray8 {
        width,
        height: 64 / width,
        data: &[17; 64],
    };

    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Courier");
    assert!(builder.add_image(b"Im1", &image(8)));
    assert!(builder.add_shading(b"Sh1", &gradient(1.0)));
    page(
        &mut builder,
        b"BT /F1 10 Tf 40 300 Td (Three words here) Tj ET\n\
          BT /F1 10 Tf 40 280 Td (A second line) Tj ET\n\
          40 200 20 10 re f 80 200 20 10 re f 1 w 120 200 m 150 220 l S\n\
          q 30 0 0 30 40.004 120.996 cm /Im1 Do Q\n\
          q 100 60 100 40 re W n /Sh1 sh Q\n",
    );
    let old = written_support::authored("one way", builder.finish());

    let mut builder = DocumentBuilder::new();
    // Names that stand for something else on the other page.
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_base_font(b"G7", b"Courier");
    assert!(builder.add_image(b"Im1", &image(4)));
    assert!(builder.add_image(b"Picture", &image(8)));
    assert!(builder.add_shading(b"Sh1", &gradient(0.0)));
    assert!(builder.add_shading(b"Bow", &gradient(1.0)));
    let inside =
        b"120 200 m 150 220 l S BT /G7 10 Tf 1 0 0 1 40 280 Tm (A second) Tj ( line) Tj ET";
    assert!(builder.add_form(b"Fm1", &form(inside, None)));
    page(
        &mut builder,
        b"q 30 0 0 30 40 121 cm /Picture Do Q /Fm1 Do\n\
          BT /G7 10 Tf 0 Tc 40 300 Td [(Thr) (ee w)] TJ 1 0 0 1 82 300 Tm (ords here) Tj ET\n\
          0 0 0 1 k 40 200 20 10 re 80 200 20 10 re f\n\
          q 100 60 100 40 re W n /Bow sh Q\n",
    );
    let new = written_support::authored("another way", builder.finish());
    let exact = VisualOptions {
        threshold: 0,
        ..VisualOptions::default()
    };
    assert_eq!(changes(&old, &new, &exact), []);

    // The same file written again, its image stored in another way.
    let options = WriteOptions {
        compress: true,
        ..WriteOptions::default()
    };
    let saved = new.editor().save(&options);
    let again = Document::open(saved).expect("the saved file opens");
    assert_eq!(changes(&old, &again, &exact), []);
}

/// What is where it was and painted another way is altered: in another colour, with another
/// line, in another font, another picture, another gradient or tile, seen through, and with more
/// of it cut off. What differs by no more than the threshold is not.
#[test]
fn what_is_painted_another_way_is_altered() {
    let document = |content: &str, builder: &mut dyn FnMut(&mut DocumentBuilder)| {
        let mut made = DocumentBuilder::new();
        made.add_base_font(b"F1", b"Courier");
        builder(&mut made);
        made.add_page(300.0, 400.0, |page| page.raw(content.as_bytes()));
        written_support::authored("painted", made.finish())
    };
    let plain = |content: &str| document(content, &mut |_| {});
    let path = VisualObjectKind::Path;
    let text = |text: &str| VisualObjectKind::Text(text.to_string());
    let area = (40.0, 200.0, 70.0, 220.0);
    let line = (39.0, 199.0, 101.0, 201.0);
    let words = (40.0, 98.0, 70.0, 108.0);
    for (old, new, kind, sides) in [
        (
            "1 0 0 rg 40 200 30 20 re f",
            "0 0 1 rg 40 200 30 20 re f",
            path.clone(),
            area,
        ),
        (
            "1 0 0 rg 40 200 30 20 re f",
            "0 0.9 1 0 k 40 200 30 20 re f",
            path.clone(),
            area,
        ),
        (
            "40 200 30 20 re f",
            "40 200 30 20 re f*",
            path.clone(),
            area,
        ),
        (
            "2 w 40 200 m 100 200 l S",
            "2 w [6 3] 0 d 40 200 m 100 200 l S",
            path.clone(),
            line,
        ),
        (
            "2 w 40 200 m 100 200 l S",
            "2 w 1 J 40 200 m 100 200 l S",
            path.clone(),
            line,
        ),
        (
            "BT /F1 10 Tf 40 100 Td (Words) Tj ET",
            "0 0.5 0 rg BT /F1 10 Tf 40 100 Td (Words) Tj ET",
            text("Words"),
            words,
        ),
        // The middle of three areas, which one path draws on the one page.
        (
            "20 20 9 9 re 40 200 30 20 re 90 20 9 9 re f",
            "20 20 9 9 re 90 20 9 9 re f 0.5 g 40 200 30 20 re f",
            path.clone(),
            area,
        ),
    ] {
        let found = changes(&plain(old), &plain(new), &VisualOptions::default());
        let altered = (kind, VisualObjectChange::Altered, Some(sides), Some(sides));
        // The red of the one is nearly that of the other.
        if new.contains(" k ") {
            let options = VisualOptions {
                threshold: 40,
                ..VisualOptions::default()
            };
            assert_eq!(changes(&plain(old), &plain(new), &options), []);
        }
        hold(&found, &[altered], &format!("{old} and {new}"));
    }

    let altered = |kind: &VisualObjectKind, sides: Sides| {
        let sides = Some(sides);
        (kind.clone(), VisualObjectChange::Altered, sides, sides)
    };
    let expect = |content: &str,
                  old: &mut dyn FnMut(&mut DocumentBuilder),
                  new: &mut dyn FnMut(&mut DocumentBuilder),
                  expected: Became| {
        let (old_document, new_document) = (document(content, old), document(content, new));
        let found = changes(&old_document, &new_document, &VisualOptions::default());
        hold(&found, &[expected], content);
        assert_eq!(
            changes(
                &old_document,
                &document(content, old),
                &VisualOptions::default()
            ),
            []
        );
    };
    // One font of the same widths for another.
    let fonts = |base: &'static [u8]| {
        move |builder: &mut DocumentBuilder| {
            builder.add_base_font(b"F2", base);
        }
    };
    expect(
        "BT /F2 10 Tf 40 100 Td (Words) Tj ET",
        &mut fonts(b"Courier"),
        &mut fonts(b"Courier-Bold"),
        altered(&text("Words"), words),
    );
    // One picture for another, one that has a mask and one that has another.
    let picture = |seed: u8, mask: Option<u8>| {
        move |builder: &mut DocumentBuilder| {
            let data = samples(seed);
            let mask = mask.map(samples);
            let soft_mask = mask.as_ref().map(|data| SoftMask {
                width: 8,
                height: 8,
                bits_per_component: 8,
                filter: None,
                data,
            });
            let image = ImageData::Compressed(CompressedImage {
                width: 8,
                height: 8,
                bits_per_component: 8,
                color_space: ImageColorSpace::DeviceGray,
                filter: None,
                data: &data,
                color_key_mask: None,
                soft_mask,
            });
            assert!(builder.add_image(b"Im", &image));
        }
    };
    for (one, other) in [
        ((3, None), (5, None)),
        ((3, None), (3, Some(5))),
        ((3, Some(7)), (3, Some(5))),
    ] {
        expect(
            "q 30 0 0 20 40 200 cm /Im Do Q",
            &mut picture(one.0, one.1),
            &mut picture(other.0, other.1),
            altered(&VisualObjectKind::Image, area),
        );
    }
    // A gradient of other colours, painted by itself and as the paint of a path; and a tile of
    // another drawing.
    let gradient = |to: f64| Shading::Axial {
        color_space: DeviceSpace::Gray,
        coords: [40.0, 0.0, 70.0, 0.0],
        function: Function::Exponential {
            domain: [0.0, 1.0],
            c0: vec![0.0],
            c1: vec![to],
            n: 1.0,
        },
        extend: (true, true),
    };
    let shaded = |to: f64| {
        move |builder: &mut DocumentBuilder| {
            assert!(builder.add_shading(b"Sh", &gradient(to)));
        }
    };
    expect(
        "q 40 200 30 20 re W n /Sh sh Q",
        &mut shaded(1.0),
        &mut shaded(0.5),
        altered(&VisualObjectKind::Shading, area),
    );
    let patterned = |to: f64| {
        move |builder: &mut DocumentBuilder| {
            let pattern = ShadingPattern {
                shading: gradient(to),
                matrix: None,
            };
            assert!(builder.add_shading_pattern(b"P1", &pattern));
        }
    };
    let content = "/Pattern cs /P1 scn 40 200 30 20 re f";
    expect(
        content,
        &mut patterned(1.0),
        &mut patterned(0.5),
        altered(&path, area),
    );
    let tiled = |cell: &'static [u8]| {
        move |builder: &mut DocumentBuilder| {
            let pattern = TilingPattern {
                bbox: [0.0, 0.0, 6.0, 6.0],
                x_step: 6.0,
                y_step: 6.0,
                matrix: None,
                tiling_type: TilingType::ConstantSpacing,
                content: cell,
            };
            assert!(builder.add_tiling_pattern(b"P1", &pattern));
        }
    };
    expect(
        content,
        &mut tiled(b"0 0 3 3 re f"),
        &mut tiled(b"0 0 3 4 re f"),
        altered(&path, area),
    );
    // Seen through: by its own opacity, and by that of the group it is in.
    let opaque = |alpha: f64| {
        move |builder: &mut DocumentBuilder| {
            let state = ExtGState {
                fill_alpha: Some(alpha),
                ..ExtGState::default()
            };
            assert!(builder.add_ext_gstate(b"Gs", &state));
            let group = TransparencyGroup {
                color_space: DeviceSpace::Rgb,
                isolated: true,
                knockout: false,
            };
            let inside = b"40 200 30 20 re f";
            assert!(builder.add_form(b"Group", &form(inside, Some(group))));
        }
    };
    for content in ["/Gs gs 40 200 30 20 re f", "/Gs gs /Group Do"] {
        expect(
            content,
            &mut opaque(1.0),
            &mut opaque(0.5),
            altered(&path, area),
        );
    }

    // Cut off by a clip, which leaves its left half: what each page shows of it.
    let old = plain("40 200 30 20 re f 40 100 30 20 re f");
    let new =
        plain("q 40 200 15 20 re W n 40 200 30 20 re f Q q 0 0 200 200 re W n 40 100 30 20 re f");
    let found = changes(&old, &new, &VisualOptions::default());
    let half = (40.0, 200.0, 55.0, 220.0);
    hold(
        &found,
        &[(
            path.clone(),
            VisualObjectChange::Altered,
            Some(area),
            Some(half),
        )],
        "a clip",
    );
    // And cut off whole it is there no more.
    let new = plain("q 0 0 9 9 re W n 40 200 30 20 re f Q 40 100 30 20 re f");
    let found = changes(&old, &new, &VisualOptions::default());
    hold(
        &found,
        &[(path, VisualObjectChange::Removed, Some(area), None)],
        "all of it cut off",
    );
}

/// Of an object that is where it was, what is not the same is told alone: the word of a line that
/// is another, the shape among a hundred that one path draws. What is in it twice is told for as
/// often as it is there.
#[test]
fn what_differs_in_an_object_is_told_alone() {
    use VisualObjectChange::{Added, Moved, Removed};
    let text = |text: &str| VisualObjectKind::Text(text.to_string());
    let on_line = |from: usize, to: usize| {
        let x = |letter: usize| 40.0 + 6.0 * letter as f64;
        // What is past the side of the page is not seen.
        Some((x(from), 98.0, x(to).min(300.0), 108.0))
    };
    let line = |words: &str| {
        let content = format!("BT /F1 10 Tf 40 100 Td ({words}) Tj ET");
        drawn_as(UPRIGHT, &content)
    };
    let old = line("the rent is 1200 pounds a month");
    for (new, gap, expected) in [
        (
            "the rent is 1350 pounds a month",
            1.0,
            vec![
                (text("20"), Removed, on_line(13, 15), None),
                (text("35"), Added, None, on_line(13, 15)),
            ],
        ),
        // A letter lies between two words, which is what they are told as one by or are not.
        (
            "the rent is 1200 pounds a month, paid in May",
            7.0,
            vec![(text(", paid in May"), Added, None, on_line(31, 44))],
        ),
        (
            "the rent is 1200 pounds a month, paid in May",
            5.0,
            vec![
                (text(","), Added, None, on_line(31, 32)),
                (text("paid"), Added, None, on_line(33, 37)),
                (text("in"), Added, None, on_line(38, 40)),
                (text("May"), Added, None, on_line(41, 44)),
            ],
        ),
        // The last letter of the first word is the same.
        (
            "one rent is 1200 pounds a year.",
            7.0,
            vec![
                (text("th"), Removed, on_line(0, 2), None),
                (text("on"), Added, None, on_line(0, 2)),
                (text("month"), Removed, on_line(26, 31), None),
                (text("year."), Added, None, on_line(26, 31)),
            ],
        ),
        // Drawn again over itself, from a letter before where the line begins.
        (
            "the rent is 1200 pounds a month) Tj -6 0 Td (the",
            7.0,
            vec![(text("the"), Added, None, Some((34.0, 98.0, 52.0, 108.0)))],
        ),
    ] {
        let options = VisualOptions {
            gap,
            ..VisualOptions::default()
        };
        let found = changes(&old, &line(new), &options);
        hold(&found, &expected, new);
    }

    // A hundred squares that one path draws: one is another, one is taken off, one is moved.
    let squares = |of: &dyn Fn(usize) -> Option<(f64, f64, f64)>| {
        let square = |at: usize| {
            let (x, y, side) = of(at)?;
            Some(format!("{x} {y} {side} {side} re\n"))
        };
        let squares: String = (0..100).filter_map(square).collect();
        drawn_as(UPRIGHT, &format!("{squares}f"))
    };
    let place = |at: usize| {
        (
            20.0 + 25.0 * (at % 10) as f64,
            20.0 + 30.0 * (at / 10) as f64,
        )
    };
    let side = |at: usize| 5.0 + (at % 7) as f64;
    let old = squares(&|at| Some((place(at).0, place(at).1, side(at))));
    let new = squares(&|at| {
        let (x, y) = place(at);
        match at {
            12 => Some((x, y, side(at) + 6.0)),
            45 => None,
            77 => Some((x + 11.5, y + 13.0, side(at))),
            _ => Some((x, y, side(at))),
        }
    });
    let sides = |at: usize, (by_x, by_y): (f64, f64), longer: f64| {
        let ((x, y), side) = (place(at), side(at) + longer);
        let (x, y) = (x + by_x, y + by_y);
        Some((x, y, x + side, y + side))
    };
    let path = VisualObjectKind::Path;
    let found = changes(&old, &new, &VisualOptions::default());
    let expected = [
        (path.clone(), Removed, sides(12, (0.0, 0.0), 0.0), None),
        (path.clone(), Added, None, sides(12, (0.0, 0.0), 6.0)),
        (path.clone(), Removed, sides(45, (0.0, 0.0), 0.0), None),
        (
            path,
            Moved,
            sides(77, (0.0, 0.0), 0.0),
            sides(77, (11.5, 13.0), 0.0),
        ),
    ];
    hold(&found, &expected, "the squares of a path");
}

/// Of several things of one shape each is the one that was moved as what is round it was: a
/// figure that is put elsewhere is told as that, though one of its marks is taken off and there
/// are others like it.
#[test]
fn what_is_moved_together_is_told_so() {
    use VisualObjectChange::{Moved, Removed};
    let mark = |x: f64, y: f64| (Thing::Area(5.0, 5.0), (x, y), RED);
    let figure = [
        mark(40.0, 300.0),
        mark(60.0, 300.0),
        (Thing::Bow, (40.0, 310.0), BLUE),
        mark(40.0, 345.0),
        mark(60.0, 345.0),
        (Thing::Text("A figure"), (90.0, 300.0), BLACK),
    ];
    let content = |things: &[Drawn]| things.iter().map(operators).collect::<String>();
    let old = drawn_as(UPRIGHT, &content(&figure));
    // The second mark is gone, and what is left is drawn from the last to the first.
    let by = |(thing, (x, y), colour): &Drawn| (*thing, (x + 100.0, y - 200.0), *colour);
    let mut left: Vec<Drawn> = figure.iter().map(by).collect();
    left.remove(1);
    left.reverse();
    let new = drawn_as(UPRIGHT, &content(&left));
    let mut expected: Vec<Became> = Vec::new();
    for (at, drawn) in figure.iter().enumerate() {
        let to = (at != 1).then(|| box_of(&by(drawn)));
        let change = if to.is_some() { Moved } else { Removed };
        expected.push((kind_of(drawn), change, Some(box_of(drawn)), to));
    }
    let found = changes(&old, &new, &VisualOptions::default());
    hold(&found, &expected, "a figure");
}

/// What is drawn is compared where the pages are laid on each other: a page that is all further
/// on has nothing moved but what was moved on it. What is left out of the pictures, by its place,
/// its layer or its class, is left out here too, and what is found has a frame in the picture.
#[test]
fn things_are_compared_as_the_pages_are_laid() {
    use VisualObjectChange::{Added, Moved, Removed};
    let things = |by: (f64, f64), and: &[Drawn]| {
        let lines = [
            "Every line of this page is further on",
            "than it was before, and so are its paths",
            "and what else there is to be seen",
        ];
        let lines = lines.iter().zip([300.0, 280.0, 260.0]);
        let mut things: Vec<Drawn> = lines
            .map(|(line, y)| (Thing::Text(line), (40.0, y), BLACK))
            .collect();
        things.push((Thing::Bow, (60.0, 200.0), RED));
        things.push((Thing::Area(90.0, 3.0), (130.0, 215.0), BLUE));
        things.push((Thing::Image(2), (200.0, 180.0), BLACK));
        things.extend(and);
        let moved = things.iter().map(|(thing, (x, y), colour)| {
            let to = (x + by.0, y - by.1);
            operators(&(*thing, to, *colour))
        });
        moved.collect::<String>()
    };
    let by = (7.3, 11.6);
    let moved = |x: f64| (Thing::Area(12.0, 8.0), (x, 120.0), GREY);
    let sides = |x: f64, by: (f64, f64)| {
        let (x, y) = (x + by.0, 120.0 - by.1);
        Some((x, y, x + 12.0, y + 8.0))
    };
    let old = drawn_as(UPRIGHT, &things((0.0, 0.0), &[moved(50.0)]));
    let new = drawn_as(UPRIGHT, &things(by, &[moved(90.0)]));
    let path = VisualObjectKind::Path;
    let options = aligned(2.0, 20.0);
    let expected = (
        path.clone(),
        Moved,
        sides(50.0, (0.0, 0.0)),
        sides(90.0, by),
    );
    hold(
        &changes(&old, &new, &options),
        &[expected],
        "laid on each other",
    );
    let corner_to_corner = changes(&old, &new, &VisualOptions::default());
    assert_eq!(corner_to_corner.len(), 7);
    assert!(corner_to_corner.iter().all(|found| found.change == Moved));

    // The rectangle is round where it was, in the old page's user space.
    let mut ignoring = options.clone();
    ignoring.ignored = vec![IgnoredRegion {
        page: Some(0),
        rect: (48.0, 118.0, 64.0, 130.0),
    }];
    let expected = (path.clone(), Added, None, sides(90.0, by));
    hold(
        &changes(&old, &new, &ignoring),
        &[expected],
        "left out where it was",
    );
    ignoring.ignored = vec![IgnoredRegion {
        page: None,
        rect: (45.0, 110.0, 110.0, 135.0),
    }];
    assert_eq!(changes(&old, &new, &ignoring), []);
    let mut no_paths = options.clone();
    no_paths.render.cull.paths = true;
    assert_eq!(changes(&old, &new, &no_paths), []);
    let mut no_content = options.clone();
    no_content.render.content = false;
    assert_eq!(changes(&old, &new, &no_content), []);

    // What is in a layer that is off is not on the page, and is where the layer is turned on.
    let layered = |is_there: bool| {
        let mut builder = DocumentBuilder::new();
        let layer = builder.add_layer("Notes", false).expect("a layer");
        builder.add_page(200.0, 200.0, |page| {
            page.raw(b"20 20 50 50 re f\n");
            if is_there {
                page.optional(layer, |page| page.raw(b"100 100 30 30 re f\n"));
            }
        });
        written_support::authored("a layer", builder.finish())
    };
    let (old, new) = (layered(true), layered(false));
    assert_eq!(changes(&old, &new, &VisualOptions::default()), []);
    let layers = old.layers();
    let mut shown = VisualOptions::default();
    shown.render.layers.overrides = vec![(layers[0].reference, true)];
    let gone = (path, Removed, Some((100.0, 100.0, 130.0, 130.0)), None);
    hold(&changes(&old, &new, &shown), &[gone], "a layer turned on");
}

/// The picture of a comparison has a frame round each thing that is not the same, a pixel wide
/// and in the colour of the page that has it there; nothing else of it is another.
#[test]
fn the_overlay_frames_what_is_not_the_same() {
    let colours = OverlayColours {
        old: [200, 0, 10],
        new: [0, 200, 20],
        both: [0, 30, 200],
    };
    let there = (Thing::Text("There on both"), (40.0, 340.0), BLACK);
    let content = |things: &[Drawn]| things.iter().map(operators).collect::<String>();
    let old = [
        there,
        (Thing::Area(20.0, 12.0), (0.0, 290.0), RED),
        (Thing::Area(31.0, 7.0), (40.0, 100.0), RED),
        (Thing::Area(17.0, 27.0), (200.0, 200.0), RED),
    ];
    let new = [
        there,
        (Thing::Area(31.0, 7.0), (60.0, 120.0), RED),
        (Thing::Area(17.0, 27.0), (200.0, 200.0), BLUE),
    ];
    let old = first(&drawn_as(UPRIGHT, &content(&old)));
    let new = first(&drawn_as(UPRIGHT, &content(&new)));
    let mut options = VisualOptions {
        colours,
        ..VisualOptions::default()
    };
    let (_, mut expected) = old.compare_overlaid(&new, &options);
    // Each a pixel to the outside: from the left, the top, the right and the bottom.
    for ((left, top, right, bottom), colour) in [
        // Which begins at the left side of the page, where there is no room for a line.
        ((-1i64, 195i64, 40i64, 220i64), colours.old),
        ((79, 585, 142, 600), colours.old),
        ((119, 545, 182, 560), colours.new),
        ((399, 345, 434, 400), colours.both),
    ] {
        for y in top..=bottom {
            for x in left.max(0)..=right {
                if x == left || x == right || y == top || y == bottom {
                    let at = y as usize * expected.stride + 3 * x as usize;
                    expected.data[at..at + 3].copy_from_slice(&colour);
                }
            }
        }
    }
    options.objects = true;
    let (found, overlay) = old.compare_overlaid(&new, &options);
    assert_eq!(found, old.compare_visually(&new, &options));
    assert_eq!(found.objects.expect("asked for").changes.len(), 3);
    assert!(
        overlay.data == expected.data,
        "the pictures are not the same"
    );
}

/// A page of a book that a test makes: which words are on it, none where that is nought, and
/// whether one of its lines is another.
type Leaf = (u64, bool);

/// A document of pages of 22 lines of words, all of it `by` further to the right and down than
/// where the test has it, over what `ground` draws.
fn book(pages: &[Leaf], by: (f64, f64), ground: &str) -> Document {
    const WORDS: [&str; 12] = [
        "rent", "of", "the", "landlord", "garden", "in", "a", "year", "and", "house", "payable",
        "quarters",
    ];
    let mut builder = with_face();
    for (words, is_changed) in pages {
        builder.add_page(300.0, 400.0, |page| {
            page.raw(ground.as_bytes());
            let mut seed = words.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            for line in 0..if *words == 0 { 0 } else { 22 } {
                let word = |_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    WORDS[(seed % 12) as usize]
                };
                let mut words = (0..7).map(word).collect::<Vec<_>>().join(" ");
                if *is_changed && line == 11 {
                    words = "This line alone is another".to_string();
                }
                let (x, y) = (30.0 + by.0, 360.0 - 15.0 * f64::from(line) - by.1);
                page.text(b"F1", 10.0, x, y, &words);
            }
        });
    }
    written_support::authored("a book", builder.finish())
}

/// Which pages of two documents were compared with which, and whether they are the same.
fn pairs(comparison: &VisualComparison) -> Vec<(Option<u32>, Option<u32>, bool)> {
    let pair = |pair: &VisualPair| match pair {
        VisualPair::Compared(page) => (Some(page.old.page), Some(page.new.page), page.is_same()),
        VisualPair::Removed(page) => (Some(*page), None, false),
        VisualPair::Added(page) => (None, Some(*page), false),
        other => panic!("{other:?}"),
    };
    comparison.pages.iter().map(pair).collect()
}

/// **A page is compared with the page that it was**, whatever was put in before it or taken out:
/// a page that only one of two documents has is said to be that, a page with one other line is
/// compared with the one it was, and pages that have nothing in common are compared one after the
/// other.
#[test]
fn documents_are_compared_page_by_page() {
    let is = |of_old: u32, of_new: u32| (Some(of_old), Some(of_new), true);
    let changed = |of_old: u32, of_new: u32| (Some(of_old), Some(of_new), false);
    let removed = |page: u32| (Some(page), None, false);
    let added = |page: u32| (None, Some(page), false);
    let plain = |pages: &[u64]| {
        pages
            .iter()
            .map(|words| (*words, false))
            .collect::<Vec<Leaf>>()
    };
    // The ground of a slide, which is on every page, and what is written on it.
    let slide = "0.1 0.15 0.3 rg 0 0 300 400 re f 1 g\n";
    for (ground, old, new, expected) in [
        (
            "",
            plain(&[1, 2, 3]),
            plain(&[1, 2, 3]),
            vec![is(0, 0), is(1, 1), is(2, 2)],
        ),
        // One put in, one changed and one taken out.
        (
            "",
            plain(&[1, 2, 3, 4, 5]),
            vec![(1, false), (9, false), (2, false), (3, true), (5, false)],
            vec![
                is(0, 0),
                added(1),
                is(1, 2),
                changed(2, 3),
                removed(3),
                is(4, 4),
            ],
        ),
        // As many pages, one further on.
        (
            slide,
            plain(&[1, 2, 3, 4]),
            plain(&[2, 3, 4, 5]),
            vec![removed(0), is(1, 0), is(2, 1), is(3, 2), added(3)],
        ),
        (
            "",
            plain(&[1, 2]),
            plain(&[9, 1]),
            vec![added(0), is(0, 1), removed(1)],
        ),
        (
            slide,
            plain(&[1, 2]),
            plain(&[9, 1]),
            vec![added(0), is(0, 1), removed(1)],
        ),
        ("", plain(&[1]), plain(&[2]), vec![changed(0, 0)]),
        // Blank pages, and none at all.
        (
            "",
            plain(&[0, 0, 1]),
            plain(&[0, 1]),
            vec![is(0, 0), removed(1), is(2, 1)],
        ),
        ("", plain(&[1]), plain(&[0, 1]), vec![added(0), is(0, 1)]),
    ] {
        let [old, new] = [old, new].map(|pages| book(&pages, (0.0, 0.0), ground));
        let options = aligned(1.0, 0.0);
        let found = old.compare_visually(&new, &options).expect("both are read");
        assert_eq!(pairs(&found), expected);
        assert_eq!(
            found.is_same(),
            expected.iter().all(|(_, _, is_same)| *is_same)
        );
        // Each pair is what the two pages are found to be.
        for pair in &found.pages {
            if let VisualPair::Compared(page) = pair {
                let (one, other) = (old.page(page.old.page), new.page(page.new.page));
                let (one, other) = one.zip(other).expect("the pages");
                assert_eq!(*page, one.compare_visually(&other, &options));
            }
        }
        // And the other way round.
        let back = new.compare_visually(&old, &options).expect("both are read");
        let turned = expected
            .iter()
            .map(|(old, new, is_same)| (*new, *old, *is_same));
        let mut turned: Vec<_> = turned.collect();
        let mut back = pairs(&back);
        // What only one of the two has is in no order with what only the other has.
        turned.sort_unstable();
        back.sort_unstable();
        assert_eq!(back, turned);
    }

    // More pages on the one side that have nothing in common with the other's: as many pairs as
    // there can be.
    let old = book(&plain(&[1, 2]), (0.0, 0.0), "");
    let new = book(&plain(&[6, 7, 8]), (0.0, 0.0), "");
    let found = old
        .compare_visually(&new, &aligned(1.0, 0.0))
        .expect("both are read");
    let both = pairs(&found)
        .iter()
        .filter(|pair| pair.0.is_some() && pair.1.is_some())
        .count();
    assert_eq!((found.pages.len(), both), (3, 2));
    // A page that lies a little further on is the page it was, in whole points and in parts of
    // one, up to half as far as there is between a pixel and the next.
    let old = book(&plain(&[1, 2, 3, 4]), (0.0, 0.0), "");
    for by in [(7.4, -5.2), (-4.5, 1.5), (3.0, 9.0)] {
        let new = [(1, false), (8, false), (2, false), (3, true), (4, false)];
        let new = book(&new, by, "");
        let found = old
            .compare_visually(&new, &aligned(1.0, 12.0))
            .expect("both are read");
        let expected = [is(0, 0), added(1), is(1, 2), changed(2, 3), is(3, 4)];
        assert_eq!(pairs(&found), expected, "{by:?}");
    }

    // A page of another size is the page it was, and is not the same.
    let sheet = |sizes: &[(f64, f64)]| {
        let mut builder = DocumentBuilder::new();
        for (at, (width, height)) in sizes.iter().enumerate() {
            builder.add_page(*width, *height, |page| {
                page.raw(format!("{} 30 25 40 re f", 20 + 40 * at).as_bytes());
            });
        }
        written_support::authored("sheets", builder.finish())
    };
    let old = sheet(&[(200.0, 100.0), (200.0, 100.0), (200.0, 100.0)]);
    let new = sheet(&[(200.0, 100.0), (220.0, 100.0), (200.0, 100.0)]);
    let found = old
        .compare_visually(&new, &VisualOptions::default())
        .expect("both are read");
    assert_eq!(pairs(&found), [is(0, 0), changed(1, 1), is(2, 2)]);

    let path = format!(
        "{}/../../testdata/encrypted-aes256.pdf",
        env!("CARGO_MANIFEST_DIR")
    );
    let locked = Document::open(std::fs::read(path).expect("the fixture")).expect("it opens");
    for (one, other, document) in [
        (&locked, &old, ComparedDocument::Old),
        (&old, &locked, ComparedDocument::New),
    ] {
        let refused = one.compare_visually(other, &VisualOptions::default());
        let error = DocumentError::PasswordRequired;
        assert_eq!(refused, Err(CompareError::Unreadable { document, error }));
    }
}
