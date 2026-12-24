//! Two pages compared by their pictures ([`Page::compare_visually`]): where they differ, held to
//! pages of areas that the test puts on its own grid.

#[path = "written_support/mod.rs"]
mod written_support;

use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, IgnoredRegion, ImageData, OverlayColours, Page, PixelFormat,
    PixelRegion, RenderOptions, VisualOptions, VisualRegion, VisualSide, WriteOptions,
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
